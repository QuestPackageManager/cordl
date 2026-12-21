use std::str::FromStr;

#[derive(Clone, Debug, Default)]
pub enum Visibility {
    Public,
    #[default]
    Private,
}

#[derive(Clone)]
pub struct RustStruct {
    pub fields: Vec<RustField>,
    pub packing: Option<u32>,
}
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash, Clone)]
pub struct RustGeneric {
    pub name: String,
    pub bounds: Vec<String>,
}

impl FromStr for RustGeneric {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(RustGeneric {
            name: s.to_string(),
            bounds: Default::default(),
        })
    }
}

impl From<String> for RustGeneric {
    fn from(value: String) -> Self {
        RustGeneric {
            name: value,
            bounds: Default::default(),
        }
    }
}

impl ToString for RustGeneric {
    fn to_string(&self) -> String {
        match self.bounds.is_empty() {
            true => self.name.clone(),
            false => format!("{}: {}", self.name, self.bounds.join("+")),
        }
    }
}

#[derive(Clone)]
pub struct RustUnion {
    pub fields: Vec<RustField>,
}

#[derive(Clone)]

pub struct ConstRustField {
    pub name: syn::Ident,
    pub field_type: syn::Type,
    pub value: syn::Expr,
    pub visibility: Visibility,
}

#[derive(Clone)]
pub struct RustField {
    pub name: syn::Ident,
    pub field_type: syn::Type,
    pub visibility: Visibility,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MethodKind {
    Instance,
    Static,
    /// Looked up in the vtable of the object's runtime class.
    Virtual { slot: u16 },
    Constructor,
}

impl MethodKind {
    pub fn has_self(self) -> bool {
        matches!(self, Self::Instance | Self::Virtual { .. })
    }
}

#[derive(Clone)]
pub struct RustMethod {
    pub kind: MethodKind,
    pub name: String,
    pub cs_name: String,
    pub generics: Vec<String>,
    pub params: Vec<RustParam>,
    /// `None` for `void`, and for constructors.
    pub return_type: Option<syn::Type>,
}

/// An alias in a type to one nested in it.
#[derive(Clone)]
pub struct RustNestedType {
    pub name: String,
    pub generics: Vec<String>,
    pub target: syn::TypePath,
    pub visibility: Visibility,
    pub feature: String,
}

#[derive(Clone)]
pub struct RustParam {
    pub name: syn::Ident,
    pub param_type: syn::Type,
}
