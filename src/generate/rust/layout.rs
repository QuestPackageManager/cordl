//! The parts of a layout that depend on the members of other types, so they
//! need every type to be built first, and so do constants of an enum type.

use ahash::{AHashMap, AHashSet};

use super::{
    krate::Modules,
    model::{Kind, ParentLayout, RustConst, RustField, RustType},
    names::unique_name,
    types::RustTy,
};

/// Fills in what `build` could not know.
pub fn complete(modules: &mut Modules, is_msvc: bool) {
    let types = Types {
        by_path: modules.values().flatten().map(|ty| (ty.name.path.as_str(), ty)).collect(),
        is_msvc,
    };
    let completed: Vec<_> = modules
        .values()
        .flatten()
        .map(|ty| (types.complete_kind(ty), types.complete_consts(ty), types.safe_getters(ty)))
        .collect();
    for (ty, (kind, consts, safe_getters)) in modules.values_mut().flatten().zip(completed) {
        ty.kind = kind;
        ty.consts = consts;
        for (accessor, is_safe) in ty.accessors.iter_mut().zip(safe_getters) {
            accessor.is_safe = is_safe;
        }
    }
}

struct Types<'a> {
    by_path: AHashMap<&'a str, &'a RustType>,
    is_msvc: bool,
}

impl Types<'_> {
    fn complete_kind(&self, ty: &RustType) -> Kind {
        let mut kind = ty.kind.clone();
        match &mut kind {
            Kind::Class { layout, .. } => {
                if let Some(inlined) = self.inline_parent(ty) {
                    *layout = inlined;
                }
            }
            Kind::Struct { has_default, .. } => *has_default = self.has_default(ty),
            Kind::Interface | Kind::Enum { .. } => {}
        }
        kind
    }

    fn complete_consts(&self, ty: &RustType) -> Vec<RustConst> {
        match ty.kind {
            // These are the variants themselves.
            Kind::Enum { .. } => ty.consts.clone(),
            _ => ty.consts.iter().map(|c| self.enum_const(c).unwrap_or_else(|| c.clone())).collect(),
        }
    }

    fn safe_getters(&self, ty: &RustType) -> Vec<bool> {
        let generics = &ty.name.generics;
        ty.accessors.iter().map(|a| a.is_safe && self.zero_is_valid(&a.ty, generics)).collect()
    }

    /// A constant with the variant of its enum type instead of the number.
    fn enum_const(&self, constant: &RustConst) -> Option<RustConst> {
        let RustTy::Named { path, args } = &constant.ty else { return None };
        let ty = self.by_path.get(path.as_str())?;
        let Kind::Enum { repr } = ty.kind else { return None };
        let variant = ty.consts.iter().find(|variant| variant.value == constant.value);
        let value = match variant {
            Some(variant) => format!("<{}>::{}", constant.ty, variant.name),
            None if !args.is_empty() => {
                format!("{path}({}, ::std::marker::PhantomData)", constant.value)
            }
            None if ty.consts.is_empty() => format!("{path}({})", constant.value),
            // A Rust enum can't have a value without a variant, such as two
            // flags at once. This one stays a number.
            None => return Some(RustConst { ty: RustTy::plain(repr), ..constant.clone() }),
        };
        Some(RustConst { value, ..constant.clone() })
    }

    /// The fields of the parents, if their size depends on a type parameter
    /// of `ty`. Then no one offset is right for the class's own fields.
    ///
    /// In `class A<T> { T value; bool flag; }` and `class B<T> : A<T> { int
    /// mine; }`, `mine` is at 0x14 if `T` is `bool` and at 0x1c if it is
    /// `long`.
    fn inline_parent(&self, ty: &RustType) -> Option<ParentLayout> {
        let Kind::Class { parent, parent_end, .. } = &ty.kind else { return None };
        // MSVC puts the fields after the whole parent, just like Rust.
        if self.is_msvc || ty.fields.is_empty() {
            return None;
        }
        let (start, fields) = self.fields_of(parent, *parent_end)?;
        let is_open = fields.iter().any(|(_, field)| field.is_open(&ty.name.generics));
        let mut used = AHashSet::new();
        let fields = fields.into_iter().map(|(name, ty)| RustField {
            is_pub: false,
            name: unique_name(&mut used, format!("__cordl_parent_{name}")),
            ty,
        });
        is_open.then(|| ParentLayout::Inlined(start, fields.collect()))
    }

    /// The fields of `class` and its parents, down to the first one without
    /// type arguments, and where the fields of that one end.
    fn fields_of(&self, class: &RustTy, end: u32) -> Option<(u32, Vec<(String, RustTy)>)> {
        let RustTy::Named { path, args } = class else { return None };
        if args.is_empty() {
            return Some((end, vec![]));
        }
        let class = self.by_path.get(path.as_str())?;
        let Kind::Class { parent, parent_end, .. } = &class.kind else { return None };
        let params = &class.name.generics;
        let (start, mut fields) = self.fields_of(&parent.with_args(params, args), *parent_end)?;
        let own = class.fields.iter().map(|f| (f.name.clone(), f.ty.with_args(params, args)));
        fields.extend(own);
        Some((start, fields))
    }

    fn has_default(&self, ty: &RustType) -> bool {
        let has_padding = ty.fields.iter().any(|field| !field.is_pub);
        has_padding && matches!(ty.kind, Kind::Struct { packed: None, .. }) && self.can_be_zero(ty)
    }

    /// Whether a value of all zeros is valid. It is not for a Rust enum that
    /// has variants, but none for 0.
    fn can_be_zero(&self, ty: &RustType) -> bool {
        match &ty.kind {
            Kind::Struct { .. } => {
                ty.fields.iter().all(|field| self.zero_is_valid(&field.ty, &ty.name.generics))
            }
            Kind::Enum { repr } => {
                // An enum in a generic type is a number, like one without variants.
                let is_number = ty.consts.is_empty() || !ty.name.generics.is_empty();
                is_number || ty.consts.iter().any(|c| c.value == format!("0{repr}"))
            }
            Kind::Class { .. } | Kind::Interface => false,
        }
    }

    fn zero_is_valid(&self, ty: &RustTy, generics: &[String]) -> bool {
        match ty {
            RustTy::Plain(name) => !generics.contains(name),
            ty if *ty == RustTy::char() => true,
            RustTy::Named { path, .. } => {
                self.by_path.get(path.as_str()).is_some_and(|ty| self.can_be_zero(ty))
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::rust::dsl::tests::ty;
    use std::path::Path;

    fn class(name: &str, parent: RustTy, parent_end: u32, fields: &[(&str, &str)]) -> RustType {
        let kind = Kind::Class {
            parent,
            parent_end,
            layout: ParentLayout::Embedded,
            is_abstract: false,
            is_unity_object: false,
        };
        with_fields(ty(name, &["T"], kind), fields)
    }

    fn with_fields(mut ty: RustType, fields: &[(&str, &str)]) -> RustType {
        ty.fields = fields
            .iter()
            .map(|(name, ty)| RustField { is_pub: true, name: name.to_string(), ty: RustTy::plain(*ty) })
            .collect();
        ty
    }

    fn generic(name: &str, arg: &str) -> RustTy {
        RustTy::Named { path: format!("crate::HMUI::{name}"), args: vec![RustTy::plain(arg)] }
    }

    #[test]
    fn open_parents_are_inlined() {
        let mut modules = Modules::from([(
            "HMUI".into(),
            vec![
                class("A", RustTy::object(), 0x10, &[("value", "T"), ("flag", "bool")]),
                class("B", generic("A", "T"), 0x19, &[("value", "i32")]),
                class("C", generic("B", "T"), 0x20, &[("mine", "bool")]),
                class("Closed", generic("A", "i32"), 0x15, &[("mine", "bool")]),
            ],
        )]);
        complete(&mut modules, false);
        let types = &modules[Path::new("HMUI")];
        let inlined = |ty: &RustType| match &ty.kind {
            Kind::Class { layout: ParentLayout::Inlined(start, fields), .. } => {
                Some((*start, fields.iter().map(|f| format!("{}: {}", f.name, f.ty)).collect()))
            }
            _ => None::<(u32, Vec<String>)>,
        };
        assert_eq!(inlined(&types[0]), None);
        let a = ["__cordl_parent_value: T", "__cordl_parent_flag: bool"].map(str::to_owned);
        assert_eq!(inlined(&types[1]), Some((0x10, a.to_vec())));
        let b = [a.to_vec(), vec!["__cordl_parent_value_1: i32".to_owned()]].concat();
        assert_eq!(inlined(&types[2]), Some((0x10, b)));
        assert_eq!(inlined(&types[3]), None);
    }

    #[test]
    fn padded_structs_have_a_default_if_zero_is_valid() {
        let padded = |name, field: RustTy| {
            let mut ty = ty(name, &[], Kind::Struct { packed: None, has_default: false });
            let padding = RustTy::Padding { size: 4, alignment: 1 };
            ty.fields = vec![
                RustField { is_pub: true, name: "field".into(), ty: field },
                RustField { is_pub: false, name: "__cordl_padding".into(), ty: padding },
            ];
            ty
        };
        let mode = |name, value: &str| {
            let mut ty = ty(name, &[], Kind::Enum { repr: "i32" });
            let (name, value) = ("First".into(), value.into());
            ty.consts = vec![RustConst { name, cs_name: "First".into(), ty: RustTy::plain("i32"), value }];
            ty
        };
        let named = |name| RustTy::Named { path: format!("crate::HMUI::{name}"), args: vec![] };
        let mut modules = Modules::from([(
            "HMUI".into(),
            vec![
                padded("Number", RustTy::plain("i32")),
                padded("Zero", named("FromZero")),
                padded("One", named("FromOne")),
                mode("FromZero", "0i32"),
                mode("FromOne", "1i32"),
            ],
        )]);
        complete(&mut modules, false);
        let has_default = modules[Path::new("HMUI")]
            .iter()
            .map(|ty| matches!(ty.kind, Kind::Struct { has_default: true, .. }));
        assert_eq!(has_default.collect::<Vec<_>>(), [true, true, false, false, false]);
    }

    #[test]
    fn constants_of_an_enum_type() {
        let constant = |name: &str, ty, value: &str| RustConst {
            name: name.into(),
            cs_name: name.into(),
            ty,
            value: value.into(),
        };
        let mode = |args| RustTy::Named { path: "crate::HMUI::Mode".into(), args };
        let kind = || Kind::Enum { repr: "i32" };
        let mut with_variant = ty("Mode", &[], kind());
        with_variant.consts = vec![constant("On", mode(vec![]), "1i32")];
        let mut generic_enum = ty("Inner", &["T"], kind());
        generic_enum.consts = vec![constant("On", generic("Inner", "T"), "1i32")];
        let mut class = class("Foo", RustTy::object(), 0x10, &[]);
        class.consts = vec![
            constant("named", mode(vec![]), "1i32"),
            constant("unnamed", mode(vec![]), "3i32"),
            constant("empty", RustTy::Named { path: "crate::HMUI::Empty".into(), args: vec![] }, "2i32"),
            constant("generic", generic("Inner", "T"), "1i32"),
            constant("generic_unnamed", generic("Inner", "T"), "3i32"),
            constant("number", RustTy::plain("i32"), "1i32"),
        ];
        let empty = ty("Empty", &[], kind());
        let mut modules =
            Modules::from([("HMUI".into(), vec![with_variant, generic_enum, empty, class])]);
        complete(&mut modules, false);
        let types = &modules[Path::new("HMUI")];
        assert_eq!(types[0].consts[0].value, "1i32");
        let consts = types[3].consts.iter().map(|c| format!("{}: {} = {}", c.name, c.ty, c.value));
        assert_eq!(consts.collect::<Vec<_>>(), [
            "named: crate::HMUI::Mode = <crate::HMUI::Mode>::On",
            "unnamed: i32 = 3i32",
            "empty: crate::HMUI::Empty = crate::HMUI::Empty(2i32)",
            "generic: crate::HMUI::Inner<T> = <crate::HMUI::Inner<T>>::On",
            "generic_unnamed: crate::HMUI::Inner<T> = \
             crate::HMUI::Inner(3i32, ::std::marker::PhantomData)",
            "number: i32 = 1i32",
        ]);
    }
}
