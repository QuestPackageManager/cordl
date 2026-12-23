use std::fmt::{self, Display, Formatter};

use itertools::Itertools;

/// A type as it appears in a field or a signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RustTy {
    /// A primitive, a type parameter or a number: `i32`, `T`.
    Plain(String),
    Named {
        path: String,
        args: Vec<RustTy>,
    },
    /// A reference to an object. Classes always appear in one.
    Gc(Box<RustTy>),
    /// An object of a class that has no Rust type.
    OpaqueObject,
    /// A struct of `size` bytes that has no Rust type.
    OpaqueValue { size: u32 },
    /// Bytes of a struct that have no field of their own.
    Padding { size: usize, alignment: u8 },
}

impl RustTy {
    pub fn plain(name: impl Into<String>) -> Self {
        Self::Plain(name.into())
    }

    /// A type of libil2cpp, which generated files import as `__il`.
    pub fn runtime(name: &str, args: Vec<RustTy>) -> Self {
        Self::Named { path: format!("__il::{name}"), args }
    }

    pub fn object() -> Self {
        Self::runtime("Il2CppObject", vec![])
    }

    /// A C# `char` is a UTF-16 code unit. Rust's has 4 bytes.
    pub fn char() -> Self {
        Self::runtime("Il2CppChar", vec![])
    }

    pub fn gc(self) -> Self {
        Self::Gc(Box::new(self))
    }

    /// The class itself, where a type is named and not referred to.
    pub fn without_gc(self) -> Self {
        match self {
            Self::Gc(class) => *class,
            other => other,
        }
    }

    /// The `T` of a `ref T`.
    pub fn ref_target(&self) -> Option<&Self> {
        match self {
            Self::Named { path, args } if path == "__il::ByRef" || path == "__il::ByRefMut" => {
                args.first()
            }
            _ => None,
        }
    }

    /// Whether the size of the type depends on one of `params`.
    pub fn is_open(&self, params: &[String]) -> bool {
        match self {
            Self::Plain(name) => params.contains(name),
            Self::Named { args, .. } => args.iter().any(|arg| arg.is_open(params)),
            _ => false,
        }
    }

    /// The type with `args` in place of `params`.
    pub fn with_args(&self, params: &[String], args: &[RustTy]) -> Self {
        match self {
            Self::Plain(name) => match params.iter().position(|param| param == name) {
                Some(index) => args[index].clone(),
                None => self.clone(),
            },
            Self::Named { path, args: own } => Self::Named {
                path: path.clone(),
                args: own.iter().map(|arg| arg.with_args(params, args)).collect(),
            },
            Self::Gc(class) => class.with_args(params, args).gc(),
            _ => self.clone(),
        }
    }

    /// The name without path and arguments, which overloads are named after.
    pub fn base_name(&self) -> &str {
        match self {
            Self::Plain(name) => name,
            Self::Named { path, .. } => path.rsplit("::").next().unwrap_or(path),
            Self::Gc(class) => class.base_name(),
            Self::OpaqueObject => "Gc",
            Self::OpaqueValue { .. } | Self::Padding { .. } => "ValueTypePadding",
        }
    }
}

impl Display for RustTy {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plain(name) => f.write_str(name),
            Self::Named { path, args } if args.is_empty() => f.write_str(path),
            Self::Named { path, args } => write!(f, "{path}<{}>", args.iter().join(", ")),
            Self::Gc(class) => write!(f, "__il::Gc<{class}>"),
            Self::OpaqueObject => write!(f, "{}", Self::object().gc()),
            Self::OpaqueValue { size } => write!(f, "__il::ValueTypePadding<{size}>"),
            Self::Padding { size, alignment } => {
                write!(f, "crate::__cordl::Padding<{size}, u{}>", *alignment as u32 * 8)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_arguments() {
        let params = ["T".to_owned()];
        let list = RustTy::Named { path: "crate::List_1".into(), args: vec![RustTy::plain("T")] };
        assert!(list.is_open(&params));
        assert!(!list.clone().gc().is_open(&params));
        let closed = list.gc().with_args(&params, &[RustTy::plain("i32")]);
        assert_eq!(closed.to_string(), "__il::Gc<crate::List_1<i32>>");
    }

    #[test]
    fn display() {
        let list = RustTy::Named {
            path: "crate::System::Pair_2".into(),
            args: vec![RustTy::plain("T"), RustTy::runtime("Il2CppString", vec![]).gc()],
        };
        assert_eq!(list.base_name(), "Pair_2");
        assert_eq!(
            list.gc().to_string(),
            "__il::Gc<crate::System::Pair_2<T, __il::Gc<__il::Il2CppString>>>"
        );
        let padding = RustTy::Padding { size: 12, alignment: 4 };
        assert_eq!(padding.to_string(), "crate::__cordl::Padding<12, u32>");
    }
}
