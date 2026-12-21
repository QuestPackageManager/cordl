//! The generated types, as plain data. `dsl.rs` prints them.

use ahash::AHashSet;

use super::{names::TypeName, types::RustTy};

/// One `cordl_type!` call. Its lists are in the order they are printed in.
pub struct RustType {
    pub name: TypeName,
    pub kind: Kind,
    pub implements: Vec<RustTy>,
    pub fields: Vec<RustField>,
    pub consts: Vec<RustConst>,
    pub nested_types: Vec<RustNestedType>,
    pub methods: Vec<RustMethod>,
    /// The features that the definition of the type needs.
    pub def_needs: AHashSet<String>,
    /// The features that its methods need.
    pub impl_needs: AHashSet<String>,
}

pub enum Kind {
    Class {
        parent: RustTy,
        /// Where the class's own fields start, if that is inside the tail
        /// padding of the parent.
        fields_at: Option<u32>,
    },
    Interface,
    Struct {
        /// The `Pack` of the struct, if it moves any field.
        packed: Option<u8>,
    },
    Enum {
        repr: &'static str,
    },
}

pub struct RustField {
    pub is_pub: bool,
    pub name: String,
    pub ty: RustTy,
}

pub struct RustConst {
    pub name: String,
    pub ty: String,
    /// A Rust expression.
    pub value: String,
}

/// An alias in a type to one nested in it.
pub struct RustNestedType {
    pub is_pub: bool,
    pub name: String,
    pub generics: Vec<String>,
    pub target: RustTy,
    pub feature: String,
}

pub struct RustMethod {
    pub kind: MethodKind,
    pub name: String,
    pub cs_name: String,
    pub generics: Vec<String>,
    pub params: Vec<RustParam>,
    /// `None` for `void`, and for constructors.
    pub return_type: Option<RustTy>,
}

pub struct RustParam {
    pub name: String,
    pub ty: RustTy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MethodKind {
    Instance,
    Static,
    /// Looked up in the vtable of the object's runtime class.
    Virtual { slot: u16 },
    Constructor,
}
