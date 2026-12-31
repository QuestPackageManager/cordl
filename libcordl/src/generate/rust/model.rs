//! The generated types, as plain data. `dsl.rs` prints them.

use ahash::AHashSet;

use super::{names::TypeName, types::RustTy};

/// One `cordl_type!` call. Its lists are in the order they are printed in.
pub struct RustType {
    pub name: TypeName,
    pub kind: Kind,
    pub implements: Vec<RustTy>,
    pub fields: Vec<RustField>,
    /// For the fields of a struct with an explicit layout, instead of `fields`.
    pub accessors: Vec<RustAccessor>,
    pub consts: Vec<RustConst>,
    /// The constants of an enum with the same value as an earlier one.
    pub aliases: Vec<RustAlias>,
    pub nested_types: Vec<RustNestedType>,
    pub methods: Vec<RustMethod>,
    /// The features that the definition of the type needs.
    pub def_needs: AHashSet<String>,
    /// The features that its methods need.
    pub impl_needs: AHashSet<String>,
}

#[derive(Clone)]
pub enum Kind {
    Class {
        parent: RustTy,
        /// Where the fields of the parent end.
        parent_end: u32,
        layout: ParentLayout,
        /// Whether C# forbids constructing it. It gets a trait listing the
        /// methods an implementation must provide, like an interface's.
        is_abstract: bool,
        /// Whether it is `UnityEngine.Object` or inherits from it. libil2cpp
        /// then checks that an object wasn't destroyed before using it.
        is_unity_object: bool,
    },
    Interface,
    Struct {
        /// The `Pack` of the struct, if it moves any field.
        packed: Option<u8>,
        /// Whether it always has a `Default`, of all zeros like in C#. That
        /// is for structs with padding, which can't be written as a literal.
        has_default: bool,
    },
    Enum {
        repr: &'static str,
    },
}

/// How the struct of a class makes room for the fields of its parent.
#[derive(Clone)]
pub enum ParentLayout {
    /// The parent is the first field.
    Embedded,
    /// The class's own fields start here, in the tail padding of the parent.
    FieldsAt(u32),
    /// The size of the parent depends on a type parameter. These are all the
    /// fields after the given offset, where the last parent without type
    /// arguments ends.
    Inlined(u32, Vec<RustField>),
}

#[derive(Clone)]
pub struct RustField {
    pub is_pub: bool,
    pub name: String,
    pub ty: RustTy,
}

/// Two functions that copy a field out of a struct and into it.
pub struct RustAccessor {
    pub getter: String,
    pub setter: String,
    pub ty: RustTy,
    pub offset: u32,
    /// Whether the getter is safe. It isn't if another field can leave a value
    /// there that the type doesn't allow, such as a `bool` of 2. In `build`,
    /// that is all it depends on. `layout::complete` also checks that zero is
    /// valid, which the struct has by default.
    pub is_safe: bool,
}

#[derive(Clone)]
pub struct RustConst {
    pub name: String,
    pub cs_name: String,
    pub ty: RustTy,
    /// A Rust expression. `build` gives a constant of an enum type the number,
    /// which `layout::complete` turns into the variant.
    pub value: String,
}

/// Another name for the variant `target` of an enum.
pub struct RustAlias {
    pub name: String,
    pub cs_name: String,
    pub target: String,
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
    /// A virtual a class declares without implementing it. The call is the
    /// same as [`MethodKind::Virtual`]'s; the kind marks the method as one
    /// an implementation must override, in the trait the type gets.
    Abstract { slot: u16 },
    Constructor,
}
