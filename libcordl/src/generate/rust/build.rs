//! Builds a [`RustType`] from a [`CsType`], once every type has a name.

use std::ops::Range;

use ahash::AHashSet;
use brocolib::runtime_metadata::Il2CppTypeEnum;
use color_eyre::eyre::{ContextCompat, Result, WrapErr, bail};
use itertools::Itertools;
use log::warn;

use crate::{
    data::type_resolver::ResolvedTypeData,
    generate::{
        cs_members::{CSMethodFlags, CsField, CsMethod, CsParam, CsValue},
        cs_type::CsType,
        metadata::CordlMetadata,
        offsets::{self, SizeAndAlignment},
        type_extensions::{TypeDefinitionExtensions, TypeDefinitionIndexExtensions},
    },
};

use super::{
    model::{
        Kind, MethodKind, ParentLayout, RustAccessor, RustAlias, RustConst, RustField, RustMethod, RustNestedType, RustParam, RustType,
    },
    names::{TypeName, TypeNames, generics, ident, overload_name, unique_name},
    resolver::{Need, Resolver, primitive},
    types::RustTy,
};

/// How many parameters `libil2cpp::Arguments` supports.
const MAX_PARAMS: usize = 32;

pub fn build(cs: &CsType, names: &TypeNames, metadata: &CordlMetadata) -> Result<RustType> {
    let name = names.get(cs.self_tag)?;
    let resolver = Resolver {
        metadata,
        names,
        owner: cs.self_tag,
        def_needs: Default::default(),
        impl_needs: Default::default(),
    };
    Builder { cs, name, resolver }
        .build()
        .wrap_err_with(|| format!("can't generate {}", cs.cs_name_components.combine_all()))
}

struct Builder<'a, 'b> {
    cs: &'a CsType,
    name: &'a TypeName,
    resolver: Resolver<'a, 'b>,
}

impl Builder<'_, '_> {
    fn build(mut self) -> Result<RustType> {
        let kind = self.kind()?;
        let implements = self.implements()?;
        let fields = match kind {
            Kind::Enum { .. } => vec![],
            Kind::Struct { .. } => self.struct_fields()?,
            Kind::Class { .. } | Kind::Interface => self.fields()?,
        };
        let consts = self.consts()?;
        // A Rust enum can't have two variants of the same value.
        let (consts, aliases) = match kind {
            Kind::Enum { .. } => split_aliases(consts),
            _ => (consts, vec![]),
        };
        let methods = self.methods()?;
        let accessors = match kind {
            Kind::Struct { .. } if self.is_explicit_layout() => self.accessors(&consts, &methods)?,
            _ => vec![],
        };
        Ok(RustType {
            name: self.name.clone(),
            kind,
            implements,
            fields,
            accessors,
            consts,
            aliases,
            nested_types: self.nested_types(),
            methods,
            def_needs: self.resolver.def_needs,
            impl_needs: self.resolver.impl_needs,
        })
    }

    fn kind(&mut self) -> Result<Kind> {
        if self.cs.is_enum_type {
            // TODO: make a `[Flags]` enum a struct around its number, like the
            // `bitflags` crate does. A Rust enum can't hold a combination such as
            // `GetField | SetField`, so a method can't be called with one, and
            // `layout::enum_const` has to leave such a constant a number.
            let repr = self.cs.enum_backing_type.context("the enum has no underlying type")?;
            return Ok(Kind::Enum { repr: primitive(repr)? });
        }
        if self.cs.is_value_type {
            // `layout::complete` finds out about the default.
            return Ok(Kind::Struct { packed: self.packed()?, has_default: false });
        }
        if self.cs.is_interface {
            return Ok(Kind::Interface);
        }
        // Only `System.Object` has no parent.
        let Some(parent) = &self.cs.parent else {
            return Ok(Kind::Class {
                parent: RustTy::object(),
                parent_end: self.resolver.metadata.object_size() as u32,
                layout: ParentLayout::Embedded,
                is_abstract: false,
                is_unity_object: false,
            });
        };
        let padding = offsets::parent_tail_padding(self.resolver.metadata, parent.ty);
        let parent_end = padding.start;
        let start = match instance_fields(self.cs).next() {
            Some(first) => {
                let is_open = self.field_ty(first)?.is_open(&self.name.generics);
                fields_at(first, is_open, padding)
            }
            None => None,
        };
        Ok(Kind::Class {
            parent: self.resolver.resolve(parent, Need::DefNeedsImpl)?.without_gc(),
            parent_end,
            layout: start.map_or(ParentLayout::Embedded, ParentLayout::FieldsAt),
            is_abstract: self.cs.is_abstract,
            is_unity_object: self.is_unity_object(),
        })
    }

    /// Whether the class is `UnityEngine.Object` or inherits from it.
    fn is_unity_object(&self) -> bool {
        let metadata = self.resolver.metadata;
        let definitions = &metadata.metadata.global_metadata.type_definitions;
        definitions[self.cs.self_tag.get_tdi()]
            .is_assignable_to(&definitions[metadata.unity_object_tdi], metadata)
    }

    fn implements(&mut self) -> Result<Vec<RustTy>> {
        let interfaces = self.cs.interfaces.iter();
        let mut interfaces: Vec<RustTy> = interfaces
            .map(|ty| Ok(self.resolver.resolve(ty, Need::ImplNeedsDef)?.without_gc()))
            .collect::<Result<_>>()?;
        interfaces.sort_by_cached_key(RustTy::to_string);
        Ok(interfaces)
    }

    fn fields(&mut self) -> Result<Vec<RustField>> {
        instance_fields(self.cs)
            .map(|f| Ok(RustField { is_pub: true, name: ident(&f.name), ty: self.field_ty(f)? }))
            .collect()
    }

    fn field_ty(&mut self, field: &CsField) -> Result<RustTy> {
        Ok(match self.resolver.resolve(&field.field_ty, Need::DefNeedsDef)? {
            // This one has no alignment, which moves the fields after it.
            RustTy::OpaqueValue { .. } => {
                let SizeAndAlignment { size, alignment, .. } = self.layout(field);
                RustTy::Padding { size, alignment }
            }
            ty => ty,
        })
    }

    fn layout(&self, field: &CsField) -> SizeAndAlignment {
        let metadata = self.resolver.metadata;
        let ty = &metadata.metadata_registration.types[field.field_ty.ty];
        offsets::get_il2cpptype_sa(metadata, ty, None)
    }

    /// The size and alignment a struct has in IL2CPP.
    fn struct_layout(&self) -> Result<(usize, u8)> {
        let info = self.cs.size_info.as_ref().context("the struct has no size")?;
        // Even a struct without fields takes a byte.
        Ok((info.instance_size.max(1) as usize, info.minimum_alignment.max(1)))
    }

    /// The `Pack` of a struct, unless its fields are no more aligned anyway.
    fn packed(&self) -> Result<Option<u8>> {
        if self.is_explicit_layout() {
            return Ok(None);
        }
        let (_, alignment) = self.struct_layout()?;
        let moves_a_field = instance_fields(self.cs).any(|f| self.layout(f).alignment > alignment);
        Ok(self.cs.size_info.as_ref().and_then(|info| info.packing).filter(|_| moves_a_field))
    }

    fn is_explicit_layout(&self) -> bool {
        let tdi = self.cs.self_tag.get_tdi();
        tdi.get_type_definition(self.resolver.metadata.metadata).is_explicit_layout()
    }

    /// The fields, and what Rust needs besides them to give the struct the
    /// size and alignment it has in IL2CPP.
    fn struct_fields(&mut self) -> Result<Vec<RustField>> {
        let (size, alignment) = self.struct_layout()?;
        let padding = |size, alignment| RustField {
            is_pub: false,
            name: "__cordl_padding".to_owned(),
            ty: RustTy::Padding { size, alignment },
        };
        // The fields can overlap, so they get `accessors` instead.
        if self.is_explicit_layout() {
            return Ok(vec![padding(size, alignment)]);
        }

        let mut fields = self.fields()?;
        // C# can set the size of a struct, such as for a `fixed` buffer,
        // which has a field for only its first element.
        let end = instance_fields(self.cs)
            .filter_map(|f| Some(f.offset? as usize + f.size))
            .max()
            .unwrap_or(0);
        if end.next_multiple_of(alignment as usize) < size {
            fields.push(padding(size - end, 1));
        }
        Ok(fields)
    }

    /// The accessors of a struct with an explicit layout.
    fn accessors(
        &mut self,
        consts: &[RustConst],
        methods: &[RustMethod],
    ) -> Result<Vec<RustAccessor>> {
        let cs = self.cs;
        let mut used: AHashSet<String> =
            consts.iter().map(|c| &c.name).chain(methods.iter().map(|m| &m.name)).cloned().collect();
        instance_fields(cs)
            .map(|field| {
                let ty = self.field_ty(field)?;
                let name = ident(&field.name);
                let is_shared = instance_fields(cs).any(|f| f.name != field.name && overlap(f, field));
                Ok(RustAccessor {
                    is_safe: !is_shared || allows_any_bits(&ty, &self.name.generics),
                    setter: unique_name(&mut used, format!("set_{name}")),
                    getter: unique_name(&mut used, name),
                    ty,
                    offset: field.offset.with_context(|| format!("{} has no offset", field.name))?,
                })
            })
            .collect()
    }

    fn consts(&mut self) -> Result<Vec<RustConst>> {
        let cs = self.cs;
        let consts = cs.fields.iter().filter(|f| f.is_const);
        let consts = match cs.is_enum_type {
            // The order of `Enum.GetValues` in C#, so that 0 comes first. It is
            // the default.
            true => consts.sorted_by_key(|f| (unsigned(f.value.as_ref()), &f.name)).collect_vec(),
            false => consts.sorted_by_key(|f| (ident(&f.name), &f.name)).collect_vec(),
        };
        consts.into_iter().filter_map(|f| self.constant(f).transpose()).collect()
    }

    fn constant(&mut self, field: &CsField) -> Result<Option<RustConst>> {
        let ty = self.resolver.resolve(&field.field_ty, Need::DefNeedsDef)?;
        let ty = match &field.field_ty.data {
            ResolvedTypeData::Primitive(Il2CppTypeEnum::String) => RustTy::plain("&'static str"),
            // The only constant of another class is null.
            _ if matches!(ty, RustTy::Gc(_) | RustTy::OpaqueObject) => return Ok(None),
            _ => ty,
        };
        let value = literal(field.value.as_ref().context("a constant has no value")?)?;
        Ok(Some(RustConst { name: ident(&field.name), cs_name: field.name.clone(), ty, value }))
    }

    fn nested_types(&self) -> Vec<RustNestedType> {
        self.resolver
            .names
            .visible(&self.cs.nested_types)
            .map(|nested| RustNestedType {
                is_pub: !nested.is_interface,
                name: match ident(&nested.cs_name) {
                    // `Deref` has a type with this name.
                    name if name == "Target" => "TargetType".to_owned(),
                    name => name,
                },
                // A nested type also lists the parameters it inherits.
                generics: nested.generics[self.name.generics.len()..].to_vec(),
                target: nested.nested_in(self.name),
                feature: nested.impl_feature.clone(),
            })
            .sorted_by_cached_key(|nested| (nested.name.clone(), nested.target.to_string()))
            .collect()
    }

    fn methods(&mut self) -> Result<Vec<RustMethod>> {
        let cs = self.cs;
        // `New` is for constructors, even in a type that has none.
        let mut used: AHashSet<String> = cs.methods.iter().map(|m| ident(&m.name)).collect();
        let by_name = cs.methods.iter().sorted_by_key(|m| &m.name).chunk_by(|m| &m.name);
        let groups = by_name.into_iter().map(|(_, overloads)| overloads.collect_vec());
        let mut methods: Vec<RustMethod> = groups
            .map(|overloads| self.method_group(&overloads, &mut used))
            .flatten_ok()
            .collect::<Result<_>>()?;

        // The constructor of a struct doesn't allocate. It has no `New`.
        if cs.is_reference_type {
            let mut used: AHashSet<String> = methods.iter().map(|m| m.name.clone()).collect();
            let signatures = cs.constructors.iter().map(|c| c.parameters.as_slice()).collect_vec();
            let signatures = self.overloads("New", &signatures)?;
            methods.extend(cs.constructors.iter().zip(signatures).map(|(c, (name, params))| {
                RustMethod {
                    kind: MethodKind::Constructor,
                    name: unique_name(&mut used, name),
                    cs_name: ".ctor".to_owned(),
                    generics: generics(c.generic_container.as_ref()),
                    params,
                    return_type: None,
                }
            }));
        }

        methods.sort_by(|a, b| a.name.cmp(&b.name));
        if let Some(name) = methods.iter().map(|m| &m.name).duplicates().next() {
            bail!("two methods have the name {name}");
        }
        methods.retain(|m| {
            let is_callable = m.params.len() <= MAX_PARAMS;
            if !is_callable {
                let (class, count) = (&self.name.path, m.params.len());
                warn!("Left out {class}::{}, which has {count} parameters", m.name);
            }
            is_callable
        });
        Ok(methods)
    }

    /// The methods that share one C# name.
    fn method_group(
        &mut self,
        overloads: &[&CsMethod],
        used: &mut AHashSet<String>,
    ) -> Result<Vec<RustMethod>> {
        let params = overloads.iter().map(|m| m.parameters.as_slice()).collect_vec();
        let signatures = self.overloads(&overloads[0].name, &params)?;
        let methods = overloads.iter().zip(signatures).map(|(m, (name, params))| {
            let name = match m.name.as_str() {
                "New" => unique_name(used, format!("_{name}")),
                _ => name,
            };
            self.method(m, name, params)
        });
        methods.collect()
    }

    fn method(&mut self, m: &CsMethod, name: String, params: Vec<RustParam>) -> Result<RustMethod> {
        let is_void = m.return_type.data == ResolvedTypeData::Primitive(Il2CppTypeEnum::Void);
        let return_type = self.resolver.resolve(&m.return_type, Need::ImplNeedsImpl)?;
        Ok(RustMethod {
            kind: self.method_kind(m)?,
            name,
            cs_name: m.name.clone(),
            generics: generics(m.generic_container.as_ref()),
            params,
            return_type: (!is_void).then_some(return_type),
        })
    }

    /// The Rust name and parameters of each overload of a method.
    fn overloads(
        &mut self,
        cs_name: &str,
        overloads: &[&[CsParam]],
    ) -> Result<Vec<(String, Vec<RustParam>)>> {
        let params: Vec<Vec<RustParam>> = overloads
            .iter()
            .map(|params| self.params(params, overloads.len() > 1))
            .try_collect()?;
        let types = params
            .iter()
            .map(|params| params.iter().map(|p| ident(p.ty.base_name())).collect_vec())
            .collect_vec();
        let names = (0..overloads.len()).map(|index| overload_name(cs_name, &types, index));
        Ok(names.zip(params).collect())
    }

    fn params(&mut self, params: &[CsParam], is_overloaded: bool) -> Result<Vec<RustParam>> {
        let mut used = AHashSet::new();
        params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                let name = match param.name.trim() {
                    "" => format!("arg{index}"),
                    _ => ident(&param.name),
                };
                if is_overloaded {
                    // Overloads also turn on the methods of these types.
                    // Mods can rely on that, so it stays.
                    self.resolver.resolve(&param.il2cpp_ty, Need::ImplNeedsImpl)?;
                }
                Ok(RustParam {
                    name: unique_name(&mut used, name),
                    ty: self.resolver.resolve(&param.il2cpp_ty, Need::ImplNeedsDef)?,
                })
            })
            .collect()
    }

    /// An object's class can override interface, virtual and abstract methods,
    /// so those are looked up in its vtable, like `should_resolve_slot` in the
    /// C++ backend. An interface's methods are abstract by definition, but it
    /// gets a trait that requires all of them, so only a class's own abstracts
    /// need the kind that says so.
    fn method_kind(&self, m: &CsMethod) -> Result<MethodKind> {
        if !m.instance {
            return Ok(MethodKind::Static);
        }
        let flags = &m.method_flags;
        let is_overridable = flags.intersects(CSMethodFlags::VIRTUAL | CSMethodFlags::ABSTRACT)
            && !flags.contains(CSMethodFlags::FINAL);
        if !self.cs.is_interface && !is_overridable {
            return Ok(MethodKind::Instance);
        }
        let slot = m.method_data.slot;
        let slot = slot.with_context(|| format!("virtual method {} has no slot", m.name))?;
        if !self.cs.is_interface && flags.contains(CSMethodFlags::ABSTRACT) {
            return Ok(MethodKind::Abstract { slot });
        }
        Ok(MethodKind::Virtual { slot })
    }
}

fn instance_fields(cs: &CsType) -> impl Iterator<Item = &CsField> {
    cs.fields.iter().filter(|f| f.instance && !f.is_const)
}

/// The value of an enum constant the way C# sorts them: negative ones come last.
fn unsigned(value: Option<&CsValue>) -> u64 {
    match value {
        Some(CsValue::U8(n)) => (*n).into(),
        Some(CsValue::U16(n)) => (*n).into(),
        Some(CsValue::U32(n)) => (*n).into(),
        Some(CsValue::U64(n)) => *n,
        Some(CsValue::I8(n)) => *n as u64,
        Some(CsValue::I16(n)) => *n as u64,
        Some(CsValue::I32(n)) => *n as u64,
        Some(CsValue::I64(n)) => *n as u64,
        _ => 0,
    }
}

/// Splits the sorted constants of an enum into the first one of each value, and
/// the others.
fn split_aliases(consts: Vec<RustConst>) -> (Vec<RustConst>, Vec<RustAlias>) {
    let mut variants: Vec<RustConst> = vec![];
    let mut aliases = vec![];
    for constant in consts {
        match variants.last() {
            Some(variant) if variant.value == constant.value => aliases.push(RustAlias {
                name: constant.name,
                cs_name: constant.cs_name,
                target: variant.name.clone(),
            }),
            _ => variants.push(constant),
        }
    }
    (variants, aliases)
}

/// Whether two fields of a struct with an explicit layout share any bytes.
fn overlap(a: &CsField, b: &CsField) -> bool {
    let range = |f: &CsField| f.offset.map(|start| start as usize..start as usize + f.size);
    match (range(a), range(b)) {
        (Some(a), Some(b)) => a.start < b.end && b.start < a.end,
        _ => false,
    }
}

/// Whether every value of the bytes is a valid value of the type.
fn allows_any_bits(ty: &RustTy, generics: &[String]) -> bool {
    match ty {
        RustTy::Plain(name) => name != "bool" && !generics.contains(name),
        RustTy::Padding { .. } => true,
        _ => *ty == RustTy::char(),
    }
}

/// Where the fields of a class start, given its first field and the padding
/// of its parent, if they start in that padding. A Rust struct can't place a
/// field in the padding of the one before it, so `cordl_type!` has to know.
fn fields_at(first: &CsField, is_open: bool, padding: Range<u32>) -> Option<u32> {
    // The offset is a guess if the type has an open `T`, whose alignment is
    // not known. Start right after the parent's fields and let Rust align it.
    let start = if is_open { padding.start } else { first.offset? };
    padding.contains(&start).then_some(start)
}

/// The value of a constant as a Rust expression.
fn literal(value: &CsValue) -> Result<String> {
    fn float(value: f64, literal: String, ty: &str) -> String {
        match value {
            f64::INFINITY => format!("{ty}::INFINITY"),
            f64::NEG_INFINITY => format!("{ty}::NEG_INFINITY"),
            _ if value.is_nan() => format!("{ty}::NAN"),
            _ => format!("{literal}{ty}"),
        }
    }

    Ok(match value {
        CsValue::String(s) => format!("{s:?}"),
        CsValue::Char(unit) => match char::from_u32((*unit).into()) {
            Some(c) => format!("__il::Il2CppChar('{}' as u16)", c.escape_default()),
            None => format!("__il::Il2CppChar({unit:#x})"), // a surrogate isn't a `char`
        },
        CsValue::Bool(b) => b.to_string(),
        CsValue::U8(n) => format!("{n}u8"),
        CsValue::U16(n) => format!("{n}u16"),
        CsValue::U32(n) => format!("{n}u32"),
        CsValue::U64(n) => format!("{n}u64"),
        CsValue::I8(n) => format!("{n}i8"),
        CsValue::I16(n) => format!("{n}i16"),
        CsValue::I32(n) => format!("{n}i32"),
        CsValue::I64(n) => format!("{n}i64"),
        CsValue::F32(n) => float((*n).into(), n.to_string(), "f32"),
        CsValue::F64(n) => float(*n, n.to_string(), "f64"),
        CsValue::Null => "Default::default()".to_owned(),
        // Only the arguments of an attribute can have these.
        CsValue::Array(_) | CsValue::Type(_) | CsValue::Enum(..) => {
            bail!("{value:?} is not the value of a constant")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::type_resolver::ResolvedType;

    fn field(data: ResolvedTypeData, offset: u32) -> CsField {
        CsField {
            name: "first".into(),
            field_ty: ResolvedType { data, ty: 0 },
            instance: true,
            readonly: false,
            is_const: false,
            offset: Some(offset),
            size: 1,
            value: None,
            brief_comment: None,
            attributes: vec![],
        }
    }

    #[test]
    fn fields_can_start_in_the_padding_of_the_parent() {
        let bool_at = |at| field(ResolvedTypeData::Primitive(Il2CppTypeEnum::Boolean), at);
        assert_eq!(fields_at(&bool_at(0xa1), false, 0xa1..0xa8), Some(0xa1));
        assert_eq!(fields_at(&bool_at(0xa4), false, 0xa1..0xa8), Some(0xa4));
        assert_eq!(fields_at(&bool_at(0xa8), false, 0xa1..0xa8), None);
        assert_eq!(fields_at(&bool_at(0xa8), false, 0xa8..0xa8), None);
        assert_eq!(fields_at(&bool_at(0xa8), true, 0xa1..0xa8), Some(0xa1));
    }

    #[test]
    fn overlapping_fields() {
        let at = |offset, size| CsField {
            size,
            ..field(ResolvedTypeData::Primitive(Il2CppTypeEnum::I4), offset)
        };
        assert!(overlap(&at(0, 4), &at(0, 1)));
        assert!(overlap(&at(3, 1), &at(0, 4)));
        assert!(!overlap(&at(0, 4), &at(4, 4)));
        assert!(!overlap(&at(4, 4), &at(0, 4)));
    }

    #[test]
    fn enum_constants_are_sorted_and_split() {
        let consts = [("Zero", 0), ("None", 0), ("Minus", -1), ("One", 1)]
            .into_iter()
            .sorted_by_key(|(name, n)| (unsigned(Some(&CsValue::I32(*n))), *name))
            .map(|(name, n)| RustConst {
                name: name.into(),
                cs_name: name.into(),
                ty: RustTy::plain("i32"),
                value: n.to_string(),
            });
        let (variants, aliases) = split_aliases(consts.collect());
        assert_eq!(variants.iter().map(|v| &v.name).collect_vec(), ["None", "One", "Minus"]);
        assert_eq!(aliases.len(), 1);
        assert_eq!((&*aliases[0].name, &*aliases[0].target), ("Zero", "None"));
    }

    #[test]
    fn literals() {
        for (value, expected) in [
            (CsValue::I32(-5), "-5i32"),
            (CsValue::F32(1.0), "1f32"),
            (CsValue::F32(0.1), "0.1f32"),
            (CsValue::F32(f32::NAN), "f32::NAN"),
            (CsValue::F64(f64::NEG_INFINITY), "f64::NEG_INFINITY"),
            (CsValue::String("a\"b\\\n".into()), r#""a\"b\\\n""#),
            (CsValue::Null, "Default::default()"),
        ] {
            assert_eq!(literal(&value).unwrap(), expected);
        }
    }
}
