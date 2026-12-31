//! Prints a [`RustType`] as one `cordl_type!` call. The macro is in
//! `cordl_internals_rs/glue/dsl.rs`, which documents the syntax.

use std::fmt::{self, Display, Formatter};

use itertools::Itertools;

use super::model::{Kind, MethodKind, ParentLayout, RustAccessor, RustMethod, RustType};

impl Display for RustType {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let (namespace, name) = &self.name.cs_lookup;
        write_comment(f, self)?;
        writeln!(f, "#[cfg(feature = {:?})]", self.name.def_feature)?;
        writeln!(f, "cordl_type! {{")?;
        match self.kind {
            Kind::Enum { .. } => writeln!(f, "    #[il2cpp({namespace:?}, {name:?})]")?,
            _ => {
                let feature = &self.name.impl_feature;
                writeln!(f, "    #[il2cpp({namespace:?}, {name:?}, feature = {feature:?})]")?;
            }
        }
        write_header(f, self)?;
        let body = match self.kind {
            Kind::Enum { .. } => variants(self),
            _ => sections(self),
        };
        match body.is_empty() {
            true => writeln!(f, " {{}}")?,
            false => writeln!(f, " {{\n{body}    }}")?,
        }
        writeln!(f, "}}")
    }
}

fn write_header(f: &mut Formatter<'_>, ty: &RustType) -> fmt::Result {
    let ident = ty.name.ident();
    let name = format!("{ident}{}", generics(&ty.name.generics));
    let contract = |f: &mut Formatter<'_>| write!(f, ", contract = {ident}_Methods");
    match &ty.kind {
        Kind::Enum { repr } => write!(f, "    enum {name}: {repr}"),
        Kind::Interface => {
            write!(f, "    interface {name}")?;
            contract(f)
        }
        Kind::Struct { packed, has_default } => {
            write!(f, "    struct {name}")?;
            if let Some(pack) = packed {
                write!(f, ", packed = {pack}")?;
            }
            if *has_default {
                write!(f, ", default = zeroed")?;
            }
            Ok(())
        }
        Kind::Class { parent, layout, is_abstract, is_unity_object, .. } => {
            write!(f, "    class {name}: {parent}")?;
            match layout {
                ParentLayout::Embedded => {}
                ParentLayout::FieldsAt(offset) => write!(f, ", fields_at = {offset:#x}")?,
                ParentLayout::Inlined(start, fields) => {
                    writeln!(f, ", parent_fields = {start:#x} {{")?;
                    for field in fields {
                        writeln!(f, "        {}: {},", field.name, field.ty)?;
                    }
                    write!(f, "    }}")?;
                }
            }
            if *is_abstract {
                contract(f)?;
            }
            if *is_unity_object {
                write!(f, ", marker = UnityObject")?;
            }
            Ok(())
        }
    }
}

/// Explains the classes that inline the fields of their parent.
fn write_comment(f: &mut Formatter<'_>, ty: &RustType) -> fmt::Result {
    if let Kind::Class { parent, layout: ParentLayout::Inlined(..), .. } = &ty.kind {
        writeln!(f, "// The parent, `{parent}`,")?;
        writeln!(f, "// stores a type parameter, so where it ends is different for each type.")?;
        writeln!(f, "// IL2CPP puts the fields of this class right after that. `parent_fields`")?;
        writeln!(f, "// repeats the ones of the parent for Rust to find the same offsets.")?;
    }
    Ok(())
}

/// One line for each constant of an enum, and then the ones that repeat a value.
fn variants(ty: &RustType) -> String {
    let line = |name: &str, value: &str, cs_name: &str| match name == cs_name {
        true => format!("        {name} = {value},\n"),
        false => format!("        {name} = {value} => {cs_name:?},\n"),
    };
    let variants = ty.consts.iter().map(|c| line(&c.name, &c.value, &c.cs_name)).join("");
    if ty.aliases.is_empty() {
        return variants;
    }
    let aliases = ty.aliases.iter().map(|a| line(&a.name, &a.target, &a.cs_name)).join("");
    format!("{variants}        ;\n{aliases}")
}

fn sections(ty: &RustType) -> String {
    let vis = |is_pub| if is_pub { "pub " } else { "" };
    [
        section("implements", ty.implements.iter().map(|i| format!("{i},"))),
        section(
            "fields",
            ty.fields.iter().map(|x| format!("{}{}: {},", vis(x.is_pub), x.name, x.ty)),
        ),
        section("accessors", ty.accessors.iter().map(accessor)),
        section(
            "consts",
            ty.consts.iter().map(|c| format!("{}: {} = {};", c.name, c.ty, c.value)),
        ),
        section(
            "types",
            ty.nested_types.iter().flat_map(|n| {
                let (vis, generics) = (vis(n.is_pub), generics(&n.generics));
                [
                    format!("#[cfg(feature = {:?})]", n.feature),
                    format!("{vis}{}{generics} = {};", n.name, n.target),
                ]
            }),
        ),
        section("methods", ty.methods.iter().map(method)),
    ]
    .concat()
}

/// `name { .. }` with one line for each item, or nothing without items.
fn section(name: &str, items: impl Iterator<Item = String>) -> String {
    let lines = items.map(|item| format!("            {item}\n")).join("");
    match lines.is_empty() {
        true => lines,
        false => format!("        {name} {{\n{lines}        }}\n"),
    }
}

/// One line of `accessors`, such as `safe fn r, set_r: u8 = 0x0;`.
fn accessor(a: &RustAccessor) -> String {
    let safety = if a.is_safe { "safe" } else { "unsafe" };
    format!("{safety} fn {}, {}: {} = {:#x};", a.getter, a.setter, a.ty, a.offset)
}

/// One line of `methods`, such as `virtual(4) fn Dispose();`.
fn method(m: &RustMethod) -> String {
    let kind = match m.kind {
        MethodKind::Instance => "inst".to_owned(),
        MethodKind::Static => "static".to_owned(),
        MethodKind::Virtual { slot } => format!("virtual({slot})"),
        MethodKind::Abstract { slot } => format!("abstract({slot})"),
        MethodKind::Constructor => "ctor".to_owned(),
    };
    let params = m.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).join(", ");
    let ret = match &m.return_type {
        None => String::new(),
        // A call gives back what the `ref` points to, but an implementation
        // returns the `ref` itself.
        Some(ty) => match ty.ref_target() {
            Some(target) => format!(" -> {target} as {ty}"),
            None => format!(" -> {ty}"),
        },
    };
    // A constructor is always looked up as `.ctor`.
    let cs_name = match m.kind != MethodKind::Constructor && m.cs_name != m.name {
        true => format!(" = {:?}", m.cs_name),
        false => String::new(),
    };
    format!("{kind} fn {}{}({params}){ret}{cs_name};", m.name, generics(&m.generics))
}

/// `<T, U>`, or nothing without generics.
fn generics(names: &[String]) -> String {
    match names.is_empty() {
        true => String::new(),
        false => format!("<{}>", names.join(", ")),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::generate::rust::{
        model::{RustAccessor, RustAlias, RustConst, RustField, RustNestedType, RustParam},
        names::TypeName,
        types::RustTy,
    };

    pub fn ty(ident: &str, generics: &[&str], kind: Kind) -> RustType {
        RustType {
            name: TypeName {
                path: format!("crate::HMUI::{ident}"),
                generics: generics.iter().map(|g| g.to_string()).collect(),
                cs_name: ident.into(),
                cs_lookup: ("HMUI".into(), ident.replace('_', "`")),
                impl_feature: format!("HMUI+{ident}"),
                def_feature: format!("cordl_class_HMUI+{ident}"),
                is_reference: true,
                is_interface: false,
                is_hidden: false,
            },
            kind,
            implements: vec![],
            fields: vec![],
            accessors: vec![],
            consts: vec![],
            aliases: vec![],
            nested_types: vec![],
            methods: vec![],
            def_needs: Default::default(),
            impl_needs: Default::default(),
        }
    }

    fn named(path: &str) -> RustTy {
        RustTy::Named { path: path.into(), args: vec![] }
    }

    #[test]
    fn class_with_every_section() {
        let method = |kind, name: &str, cs_name: &str| RustMethod {
            kind,
            name: name.into(),
            cs_name: cs_name.into(),
            generics: vec![],
            params: vec![],
            return_type: None,
        };
        let parent = named("crate::HMUI::Bar");
        let mut ty = ty("Foo_1", &["T"], Kind::Class {
            parent,
            parent_end: 0xa1,
            layout: ParentLayout::FieldsAt(0xa1),
            is_abstract: true,
            is_unity_object: true,
        });
        ty.implements = vec![named("crate::System::IDisposable")];
        ty.fields = vec![
            RustField { is_pub: true, name: "_value".into(), ty: RustTy::plain("T") },
            RustField { is_pub: false, name: "_other".into(), ty: RustTy::object().gc() },
        ];
        ty.consts =
            vec![RustConst { name: "MAX".into(), cs_name: "MAX".into(), ty: RustTy::plain("i32"), value: "3i32".into() }];
        ty.nested_types = vec![RustNestedType {
            is_pub: true,
            name: "Baz".into(),
            generics: vec!["U".into()],
            target: named("crate::HMUI::Foo_1_Baz"),
            feature: "HMUI+Foo_1+Baz".into(),
        }];
        ty.methods = vec![
            RustMethod {
                params: vec![RustParam { name: "count".into(), ty: RustTy::plain("i32") }],
                ..method(MethodKind::Constructor, "New", ".ctor")
            },
            RustMethod {
                generics: vec!["U".into()],
                return_type: Some(RustTy::plain("U")),
                ..method(MethodKind::Static, "Create", "Create")
            },
            method(MethodKind::Virtual { slot: 4 }, "Dispose", "Dispose"),
            method(MethodKind::Abstract { slot: 5 }, "Apply", "Apply"),
            RustMethod {
                return_type: Some(RustTy::runtime("ByRefMut", vec![RustTy::plain("T")])),
                ..method(MethodKind::Instance, "get_Item", "get_Item")
            },
            method(MethodKind::Instance, "_ctor", ".ctor"),
        ];
        let expected = r#"#[cfg(feature = "cordl_class_HMUI+Foo_1")]
cordl_type! {
    #[il2cpp("HMUI", "Foo`1", feature = "HMUI+Foo_1")]
    class Foo_1<T>: crate::HMUI::Bar, fields_at = 0xa1, contract = Foo_1_Methods, marker = UnityObject {
        implements {
            crate::System::IDisposable,
        }
        fields {
            pub _value: T,
            _other: __il::Gc<__il::Il2CppObject>,
        }
        consts {
            MAX: i32 = 3i32;
        }
        types {
            #[cfg(feature = "HMUI+Foo_1+Baz")]
            pub Baz<U> = crate::HMUI::Foo_1_Baz;
        }
        methods {
            ctor fn New(count: i32);
            static fn Create<U>() -> U;
            virtual(4) fn Dispose();
            abstract(5) fn Apply();
            inst fn get_Item() -> T as __il::ByRefMut<T>;
            inst fn _ctor() = ".ctor";
        }
    }
}
"#;
        assert_eq!(ty.to_string(), expected);
    }

    #[test]
    fn headers() {
        let class = |layout| Kind::Class {
            parent: named("Bar"),
            parent_end: 0x10,
            layout,
            is_abstract: false,
            is_unity_object: false,
        };
        let abstract_class = Kind::Class {
            parent: named("Bar"),
            parent_end: 0x10,
            layout: ParentLayout::Embedded,
            is_abstract: true,
            is_unity_object: false,
        };
        let value = RustField { is_pub: false, name: "a".into(), ty: RustTy::plain("T") };
        for (kind, header) in [
            (Kind::Interface, "interface Foo, contract = Foo_Methods {}"),
            (abstract_class, "class Foo: Bar, contract = Foo_Methods {}"),
            (Kind::Struct { packed: None, has_default: false }, "struct Foo {}"),
            (Kind::Struct { packed: Some(4), has_default: false }, "struct Foo, packed = 4 {}"),
            (Kind::Struct { packed: None, has_default: true }, "struct Foo, default = zeroed {}"),
            (Kind::Enum { repr: "u8" }, "enum Foo: u8 {}"),
            (class(ParentLayout::Embedded), "class Foo: Bar {}"),
            (
                class(ParentLayout::Inlined(0x10, vec![value])),
                "class Foo: Bar, parent_fields = 0x10 {\n        a: T,\n    } {}",
            ),
        ] {
            let printed = ty("Foo", &[], kind).to_string();
            assert!(printed.contains(&format!("\n    {header}\n")), "{printed}");
        }
    }

    #[test]
    fn struct_with_accessors() {
        let mut ty = ty("Foo", &[], Kind::Struct { packed: None, has_default: false });
        ty.accessors = [("r", "u8", true), ("isSet", "bool", false)]
            .map(|(name, ty, is_safe)| RustAccessor {
                getter: name.into(),
                setter: format!("set_{name}"),
                ty: RustTy::plain(ty),
                offset: 0x10,
                is_safe,
            })
            .into();
        let expected = "        accessors {
            safe fn r, set_r: u8 = 0x10;
            unsafe fn isSet, set_isSet: bool = 0x10;
        }
";
        assert!(ty.to_string().contains(expected), "{ty}");
    }

    #[test]
    fn enum_with_constants() {
        let mut ty = ty("Mode", &[], Kind::Enum { repr: "i32" });
        let constant = |name: &str, cs_name: &str, value: &str| RustConst {
            name: name.into(),
            cs_name: cs_name.into(),
            ty: RustTy::plain("i32"),
            value: value.into(),
        };
        ty.consts = vec![constant("On", "On", "1i32"), constant("_cordl_Self", "Self", "2i32")];
        let variants = "        On = 1i32,\n        _cordl_Self = 2i32 => \"Self\",\n";
        assert!(ty.to_string().contains(&format!("    enum Mode: i32 {{\n{variants}    }}\n")));
        ty.aliases =
            vec![RustAlias { name: "Yes".into(), cs_name: "Yes".into(), target: "On".into() }];
        let expected = format!("{variants}        ;\n        Yes = On,\n    }}\n");
        assert!(ty.to_string().contains(&expected), "{ty}");
    }
}
