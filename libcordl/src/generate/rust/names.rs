//! Names of Rust items, files and Cargo features, made from C# names.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use ahash::{AHashMap, AHashSet};
use color_eyre::eyre::{ContextCompat, Result};
use itertools::Itertools;

use crate::{
    data::name_components::NameComponents,
    generate::{
        cs_context_collection::TypeContextCollection, cs_members::CsGenericContainer,
        cs_type::CsType, cs_type_tag::CsTypeTag,
    },
};

use super::types::RustTy;

/// What other types need to know about a type to refer to it.
#[derive(Clone, Debug)]
pub struct TypeName {
    pub path: String,
    pub generics: Vec<String>,
    /// The C# name, without the types this one is nested in.
    pub cs_name: String,
    /// The namespace and name IL2CPP looks the class up by.
    pub cs_lookup: (String, String),
    /// Turns on the type and its methods.
    pub impl_feature: String,
    /// Turns on only the definition and its traits.
    pub def_feature: String,
    /// Whether variables of the type hold a reference.
    pub is_reference: bool,
    pub is_interface: bool,
    /// Compiler generated types get no Rust type.
    pub is_hidden: bool,
}

impl TypeName {
    fn new(cs: &CsType) -> Self {
        let name = &cs.cs_name_components;
        let namespace = name.namespace.clone().unwrap_or_default();
        let module = match namespace.as_str() {
            "" => "GlobalNamespace".to_owned(),
            namespace => clean_namespace(namespace).replace('.', "::"),
        };
        let nested_name = name.declaring_types.iter().flatten().chain([&name.name]).join("_");
        let impl_feature = feature(&name.clone().remove_generics().combine_all());
        Self {
            path: format!("crate::{module}::{}", ident(&nested_name)),
            generics: generics(cs.generic_container.as_ref()),
            cs_name: name.name.clone(),
            cs_lookup: (namespace, name.declaring_name()),
            def_feature: format!("cordl_class_{impl_feature}"),
            impl_feature,
            is_reference: cs.is_reference_type,
            is_interface: cs.is_interface,
            is_hidden: cs.is_compiler_generated,
        }
    }

    /// The path without the namespace.
    pub fn ident(&self) -> &str {
        self.path.rsplit("::").next().unwrap_or(&self.path)
    }

    /// The type itself, with its own parameters as arguments.
    pub fn to_ty(&self) -> RustTy {
        RustTy::Named {
            path: self.path.clone(),
            args: self.generics.iter().map(RustTy::plain).collect(),
        }
    }

    /// The type as `outer`, which it is nested in, refers to it. It starts with
    /// the parameters of `outer`, but obfuscators give those another name.
    pub fn nested_in(&self, outer: &Self) -> RustTy {
        let own = &self.generics[outer.generics.len()..];
        RustTy::Named {
            path: self.path.clone(),
            args: outer.generics.iter().chain(own).map(RustTy::plain).collect(),
        }
    }
}

/// The name of every type, known before any of their members.
pub struct TypeNames(AHashMap<CsTypeTag, TypeName>);

impl TypeNames {
    pub fn new(types: &TypeContextCollection) -> Self {
        let types = types.get().values().flat_map(|context| &context.typedef_types);
        Self(types.map(|(tag, cs)| (*tag, TypeName::new(cs))).collect())
    }

    pub fn get(&self, tag: CsTypeTag) -> Result<&TypeName> {
        self.0.get(&tag).with_context(|| format!("no Rust type for {tag:?}"))
    }

    /// The types in `tags` that have a Rust type.
    pub fn visible<'a>(
        &'a self,
        tags: impl IntoIterator<Item = &'a CsTypeTag>,
    ) -> impl Iterator<Item = &'a TypeName> {
        tags.into_iter().filter_map(|tag| self.0.get(tag)).filter(|name| !name.is_hidden)
    }
}

/// The names of the type parameters of a type or method.
pub fn generics(container: Option<&CsGenericContainer>) -> Vec<String> {
    container.into_iter().flat_map(|c| c.just_names()).map(|name| ident(name)).collect()
}

/// The module that holds a type and the ones nested in it, such as
/// `HMUI/AnimatedSwitchView`. Its file has `_mod` at the end of the name, to
/// not collide with a namespace.
pub fn module_path(name: &NameComponents) -> PathBuf {
    let namespace = clean_namespace(name.namespace.as_deref().unwrap_or("GlobalNamespace"));
    let file = match &name.declaring_types {
        Some(outer) => format!("{}_{}", ident(&outer.join("_")), ident(&name.name)),
        None => ident(&name.name),
    };
    Path::new(&namespace.replace('.', "/")).join(file)
}

fn clean_namespace(namespace: &str) -> String {
    namespace.replace(['<', '>', '`', '/'], "_")
}

fn feature(cs_name: &str) -> String {
    cs_name
        .replace([':', '`', '<', '>', '$', '=', ',', '|'], "_")
        .replace(['.', '/'], "+")
}

/// The feature that compiles a module: a namespace such as `UnityEngine/UI`,
/// or the file of a type such as `HMUI/AnimatedSwitchView`.
pub fn namespace_feature(module: &Path) -> String {
    let path = module.iter().map(|part| part.to_string_lossy()).join("+");
    let is_allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '.');
    let path: String = path.chars().map(|c| if is_allowed(c) { c } else { '_' }).collect();
    format!("ns_{path}")
}

/// `name`, with a number added if it is taken.
pub fn unique_name(used: &mut AHashSet<String>, name: String) -> String {
    let numbered = (1..).map(|suffix| format!("{name}_{suffix}"));
    std::iter::once(name.clone())
        .chain(numbered)
        .find(|name| used.insert(name.clone()))
        .expect("the numbers never end")
}

/// The Rust name of the overload at `index`, from the parameter types of all
/// overloads. It has the types that not every overload has in that place.
pub fn overload_name(cs_name: &str, overloads: &[Vec<String>], index: usize) -> String {
    let name = ident(cs_name);
    if overloads.len() == 1 {
        return name;
    }
    let types = &overloads[index];
    let differing = types
        .iter()
        .enumerate()
        .filter(|(i, ty)| overloads.iter().any(|other| other.get(*i) != Some(ty)))
        .map(|(_, ty)| ty)
        .collect_vec();
    let name = match differing.is_empty() {
        true => format!("{name}_{}", types.join("_")),
        false => format!("{name}_{}", differing.iter().join("_")),
    };
    match name.ends_with(char::is_numeric) {
        true => format!("{name}_{index}"),
        false => format!("{name}{index}"),
    }
}

/// A C# name as a Rust identifier. Obfuscators and compilers use characters
/// that C# itself doesn't allow.
pub fn ident(name: &str) -> String {
    if name.trim_matches(' ').is_empty() {
        return "_cordl_fixed_empty_name_whitespace".to_owned();
    }
    if is_reserved(name) {
        return format!("_cordl_{name}");
    }
    let name: String = name.chars().map(ident_char).collect();
    match name.starts_with(char::is_numeric) {
        true => format!("_cordl_{name}"),
        false => name,
    }
}

/// `c`, or what stands in for it in an identifier. Obfuscated names can differ
/// in only an unprintable character, so those become their code.
fn ident_char(c: char) -> Cow<'static, str> {
    match c {
        '_' => "_".into(),
        c if c.is_alphanumeric() => c.to_string().into(),
        c if c == ' ' || c.is_ascii_punctuation() => "_".into(),
        c => format!("_u{:x}", u32::from(c)).into(),
    }
}

/// Keywords, and names that the generated code or C headers use.
fn is_reserved(name: &str) -> bool {
    name.eq_ignore_ascii_case("mod") || matches!(
        name,
        // https://github.com/sc2ad/Il2Cpp-Modding-Codegen/blob/b3267c7099f0cc1853e57a1118d1bba3884b5f03/Codegen-CLI/Program.cs#L77-L87
        "alignas" | "alignof" | "and" | "and_eq" | "asm" | "atomic_cancel"
        | "atomic_commit" | "atomic_noexcept" | "auto" | "bitand" | "bitor" | "bool"
        | "break" | "case" | "catch" | "char" | "char8_t" | "char16_t" | "char32_t"
        | "class" | "compl" | "concept" | "const" | "consteval" | "constexpr" | "constinit"
        | "const_cast" | "continue" | "co_await" | "co_return" | "co_yield" | "decltype"
        | "default" | "delete" | "do" | "double" | "dynamic_cast" | "else" | "enum"
        | "explicit" | "export" | "extern" | "false" | "float" | "for" | "friend" | "goto"
        | "if" | "inline" | "int" | "long" | "mutable" | "namespace" | "new" | "noexcept"
        | "not" | "not_eq" | "nullptr" | "operator" | "or" | "or_eq" | "private"
        | "protected" | "public" | "reflexpr" | "register" | "reinterpret_cast"
        | "requires" | "return" | "short" | "signed" | "sizeof" | "static"
        | "static_assert" | "static_cast" | "struct" | "switch" | "synchronized"
        | "template" | "this" | "thread_local" | "throw" | "true" | "try" | "typedef"
        | "typeid" | "typename" | "union" | "unsigned" | "using" | "virtual" | "void"
        | "volatile" | "wchar_t" | "while" | "xor" | "xor_eq" | "INT_MAX" | "INT_MIN"
        | "Assert" | "bzero" | "ID" | "VERSION" | "NULL" | "EOF" | "MOD_ID" | "errno" | "linux" | "module"
        | "INFINITY" | "NAN" | "type" | "size" | "time" | "clock" | "rand" | "srand" | "exit" | "match" |
        "panic" | "assert" | "debug_assert" | "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne"
        | "unreachable" | "unimplemented" | "todo" | "trait" | "impl" | "ref" | "mut" | "as" | "use" | "pub"
        | "Ok" | "Err" | "ffi" | "c_void" | "c_char" | "c_uchar" | "c_schar" | "c_short" | "c_ushort"
        | "c_int" | "c_uint" | "c_long" | "c_ulong" | "c_longlong" | "c_ulonglong" | "c_float" | "c_double"
        | "where" | "Self" | "async" | "await" | "move" | "dyn" | "super" | "crate" | "let" | "fn" | "in"
        | "priv" | "box" | "loop" | "final" | "macro" | "override" | "self" | "gen" | "_" |
        // networking headers
        "EPERM"
        | "ENOENT" | "ESRCH" | "EINTR" | "EIO" | "ENXIO" | "E2BIG" | "ENOEXEC" | "EBADF"
        | "ECHILD" | "EAGAIN" | "ENOMEM" | "EACCES" | "EFAULT" | "ENOTBLK" | "EBUSY"
        | "EEXIST" | "EXDEV" | "ENODEV" | "ENOTDIR" | "EISDIR" | "EINVAL" | "ENFILE"
        | "EMFILE" | "ENOTTY" | "ETXTBSY" | "EFBIG" | "ENOSPC" | "ESPIPE" | "EROFS"
        | "EMLINK" | "EPIPE" | "EDOM" | "ERANGE" | "EDEADLK" | "ENAMETOOLONG" | "ENOLCK"
        | "ENOSYS" | "ENOTEMPTY" | "ELOOP" | "EWOULDBLOCK" | "ENOMSG" | "EIDRM" | "ECHRNG"
        | "EL2NSYNC" | "EL3HLT" | "EL3RST" | "ELNRNG" | "EUNATCH" | "ENOCSI" | "EL2HLT"
        | "EBADE" | "EBADR" | "EXFULL" | "ENOANO" | "EBADRQC" | "EBADSLT" | "EDEADLOCK"
        | "EBFONT" | "ENOSTR" | "ENODATA" | "ETIME" | "ENOSR" | "ENONET" | "ENOPKG"
        | "EREMOTE" | "ENOLINK" | "EADV" | "ESRMNT" | "ECOMM" | "EPROTO" | "EMULTIHOP"
        | "EDOTDOT" | "EBADMSG" | "EOVERFLOW" | "ENOTUNIQ" | "EBADFD" | "EREMCHG"
        | "ELIBACC" | "ELIBBAD" | "ELIBSCN" | "ELIBMAX" | "ELIBEXEC" | "EILSEQ"
        | "ERESTART" | "ESTRPIPE" | "EUSERS" | "ENOTSOCK" | "EDESTADDRREQ" | "EMSGSIZE"
        | "EPROTOTYPE" | "ENOPROTOOPT" | "EPROTONOSUPPORT" | "ESOCKTNOSUPPORT"
        | "EOPNOTSUPP" | "EPFNOSUPPORT" | "EAFNOSUPPORT" | "EADDRINUSE" | "EADDRNOTAVAIL"
        | "ENETDOWN" | "ENETUNREACH" | "ENETRESET" | "ECONNABORTED" | "ECONNRESET"
        | "ENOBUFS" | "EISCONN" | "ENOTCONN" | "ESHUTDOWN" | "ETOOMANYREFS" | "ETIMEDOUT"
        | "ECONNREFUSED" | "EHOSTDOWN" | "EHOSTUNREACH" | "EALREADY" | "EINPROGRESS"
        | "ESTALE" | "EUCLEAN" | "ENOTNAM" | "ENAVAIL" | "EISNAM" | "EREMOTEIO" | "EDQUOT"
        | "ENOMEDIUM" | "EMEDIUMTYPE" | "ECANCELED" | "ENOKEY" | "EKEYEXPIRED"
        | "EKEYREVOKED" | "EKEYREJECTED" | "EOWNERDEAD" | "ENOTRECOVERABLE" | "ERFKILL"
        | "EHWPOISON" | "ENOTSUP"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(namespace: &str, outer: &[&str], name: &str) -> NameComponents {
        NameComponents {
            namespace: Some(namespace.into()),
            declaring_types: Some(outer.iter().map(|s| s.to_string()).collect()),
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn nested_types_are_in_the_module_of_their_namespace() {
        let name = nested("BeatSaber.FeatureFlags", &["Configuration", "Hardcoded"], "State");
        let module = module_path(&name);
        assert_eq!(module, Path::new("BeatSaber/FeatureFlags/Configuration_Hardcoded_State"));
        assert_eq!(feature(&name.combine_all()), "BeatSaber+FeatureFlags+Configuration+Hardcoded+State");
    }

    #[test]
    fn namespace_features() {
        assert_eq!(namespace_feature(Path::new("HMUI/Switch")), "ns_HMUI+Switch");
        assert_eq!(namespace_feature(Path::new("A b/C<1>")), "ns_A_b+C_1_");
    }

    #[test]
    fn generated_names_can_collide_with_real_names() {
        let mut used = AHashSet::new();
        for (name, expected) in [("arg0", "arg0"), ("arg0_1", "arg0_1"), ("arg0", "arg0_2")] {
            assert_eq!(unique_name(&mut used, name.to_owned()), expected);
        }
    }

    #[test]
    fn identifiers() {
        for (name, rust) in
            [("type", "_cordl_type"), ("List`1", "List_1"), ("3D", "_cordl_3D"), ("Mod", "_cordl_Mod")]
        {
            assert_eq!(ident(name), rust);
        }
    }

    #[test]
    fn obfuscated_and_compiler_generated_identifiers() {
        for (name, rust) in [
            ("\u{1}", "_u1"),
            ("\u{2}", "_u2"),
            ("\t", "_u9"),
            ("\u{200b}", "_u200b"),
            ("<N>j__TPar", "_N_j__TPar"),
            ("RPC_Pull@Invoker", "RPC_Pull_Invoker"),
            ("été", "été"),
        ] {
            assert_eq!(ident(name), rust);
        }
    }

    #[test]
    fn nested_types_can_rename_inherited_parameters() {
        let name = |path: &str, generics: &[&str]| TypeName {
            path: path.into(),
            generics: generics.iter().map(|s| s.to_string()).collect(),
            cs_name: String::new(),
            cs_lookup: Default::default(),
            impl_feature: String::new(),
            def_feature: String::new(),
            is_reference: true,
            is_interface: false,
            is_hidden: false,
        };
        let nested = name("crate::Outer_1_Inner_1", &["_u1", "U"]);
        let ty = nested.nested_in(&name("crate::Outer_1", &["T"]));
        assert_eq!(ty.to_string(), "crate::Outer_1_Inner_1<T, U>");
    }

    #[test]
    fn overloads() {
        let types = |names: &[&str]| names.iter().map(|s| s.to_string()).collect_vec();
        let one = [types(&["i32"])];
        assert_eq!(overload_name("Add", &one, 0), "Add");
        let two = [types(&["i32", "Color"]), types(&["i32", "T"]), types(&["i32"])];
        assert_eq!(overload_name("Add", &two, 0), "Add_Color0");
        assert_eq!(overload_name("Add", &two, 1), "Add_T1");
        assert_eq!(overload_name("Add", &two, 2), "Add_i32_2");
    }
}
