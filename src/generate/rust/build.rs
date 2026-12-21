//! Builds a [`RustType`] from a [`CsType`], once every type has a name.

use std::ops::Range;

use ahash::{AHashMap, AHashSet};
use brocolib::runtime_metadata::Il2CppTypeEnum;
use color_eyre::eyre::{ContextCompat, Result, WrapErr, bail};
use itertools::Itertools;
use log::warn;

use crate::{
    data::type_resolver::ResolvedTypeData,
    generate::{
        cs_members::{CSMethodFlags, CsField, CsGenericContainer, CsMethod, CsParam, CsValue},
        cs_type::CsType,
        metadata::CordlMetadata,
        offsets::{self, SizeAndAlignment},
        type_extensions::{TypeDefinitionExtensions, TypeDefinitionIndexExtensions},
    },
};

use super::{
    model::{
        Kind, MethodKind, RustConst, RustField, RustMethod, RustNestedType, RustParam, RustType,
    },
    names::{TypeName, TypeNames, ident, overload_name, unique_name},
    resolver::{Need, Resolver, primitive},
    types::RustTy,
};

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
        Ok(RustType {
            name: self.name.clone(),
            kind,
            implements,
            fields,
            consts: self.consts()?,
            nested_types: self.nested_types(),
            methods: self.methods()?,
            def_needs: self.resolver.def_needs,
            impl_needs: self.resolver.impl_needs,
        })
    }

    fn kind(&mut self) -> Result<Kind> {
        if self.cs.is_enum_type {
            let repr = self.cs.enum_backing_type.context("the enum has no underlying type")?;
            return Ok(Kind::Enum { repr: primitive(repr)? });
        }
        if self.cs.is_value_type {
            return Ok(Kind::Struct { packed: self.packed()? });
        }
        if self.cs.is_interface {
            return Ok(Kind::Interface);
        }
        // Only `System.Object` has no parent.
        let Some(parent) = &self.cs.parent else {
            return Ok(Kind::Class { parent: RustTy::object(), fields_at: None });
        };
        let padding = offsets::parent_tail_padding(self.resolver.metadata, parent.ty);
        let first = instance_fields(self.cs).next();
        Ok(Kind::Class {
            parent: self.resolver.resolve(parent, Need::DefNeedsImpl)?.without_gc(),
            fields_at: first.and_then(|first| fields_at(first, padding)),
        })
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
        if field.field_ty.data == ResolvedTypeData::Primitive(Il2CppTypeEnum::Char) {
            // A C# `char` is a UTF-16 code unit. Rust's has 4 bytes.
            return Ok(RustTy::plain("u16"));
        }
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
        // TODO: accessors for the fields, which can overlap.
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

    fn consts(&mut self) -> Result<Vec<RustConst>> {
        let cs = self.cs;
        let consts: Vec<Option<RustConst>> = cs
            .fields
            .iter()
            .filter(|f| f.is_const)
            .sorted_by_key(|f| &f.name)
            .map(|f| self.constant(f))
            .try_collect()?;
        let consts = consts.into_iter().flatten();
        Ok(match cs.is_enum_type {
            // A Rust enum can't have two variants of the same value.
            true => consts.unique_by(|c| c.value.clone()).collect(),
            false => consts.sorted_by(|a, b| a.name.cmp(&b.name)).collect(),
        })
    }

    fn constant(&mut self, field: &CsField) -> Result<Option<RustConst>> {
        let ty = self.resolver.resolve(&field.field_ty, Need::DefNeedsDef)?;
        let ty = match &field.field_ty.data {
            // TODO: constants of an enum type
            ResolvedTypeData::Type(_) if !self.cs.is_enum_type => return Ok(None),
            ResolvedTypeData::Primitive(Il2CppTypeEnum::String) => "&'static str".to_owned(),
            _ => ty.to_string(),
        };
        let value = literal(field.value.as_ref().context("a constant has no value")?)?;
        Ok(Some(RustConst { name: ident(&field.name), ty, value }))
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
                target: nested.to_ty(),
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
    /// C++ backend.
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
        Ok(MethodKind::Virtual { slot })
    }
}

fn instance_fields(cs: &CsType) -> impl Iterator<Item = &CsField> {
    cs.fields.iter().filter(|f| f.instance && !f.is_const)
}

/// Where the fields of a class start, given its first field and the padding
/// of its parent, if they start in that padding. A Rust struct can't place a
/// field in the padding of the one before it, so `cordl_type!` has to know.
fn fields_at(first: &CsField, padding: Range<u32>) -> Option<u32> {
    let start = match first.field_ty.data {
        // The offset is a guess for an open `T`, whose alignment is not known.
        // Start right after the parent's fields and let Rust align it.
        ResolvedTypeData::GenericArg(..) => padding.start,
        _ => first.offset?,
    };
    padding.contains(&start).then_some(start)
}

/// Warns about classes that can have the wrong layout for some arguments.
/// Where the fields of `class B<T>: A<T>` start depends on `T` if `A` has a
/// `T` field, so there is no one offset for `fields_at`.
pub fn warn_open_parents<'a>(types: impl Iterator<Item = &'a RustType> + Clone) {
    let by_path: AHashMap<&str, &RustType> =
        types.clone().map(|ty| (ty.name.path.as_str(), ty)).collect();
    for ty in types.filter(|ty| !ty.fields.is_empty()) {
        if let Kind::Class { parent, fields_at: None } = &ty.kind
            && has_open_field(parent, &ty.name.generics, &by_path)
        {
            warn!("The layout of {} can be wrong: its parent holds a type parameter", ty.name.path);
        }
    }
}

/// Whether a class or one of its parents has a field whose size depends on
/// one of `params`.
fn has_open_field(class: &RustTy, params: &[String], types: &AHashMap<&str, &RustType>) -> bool {
    fn is_open(ty: &RustTy, params: &[String]) -> bool {
        match ty {
            RustTy::Plain(name) => params.contains(name),
            RustTy::Named { args, .. } => args.iter().any(|arg| is_open(arg, params)),
            _ => false,
        }
    }

    let RustTy::Named { path, args } = class else { return false };
    let Some(class) = types.get(path.as_str()) else { return false };
    let open_params = class.name.generics.iter().zip(args).filter(|(_, arg)| is_open(arg, params));
    let params = open_params.map(|(param, _)| param.clone()).collect_vec();
    class.fields.iter().any(|field| is_open(&field.ty, &params))
        || matches!(&class.kind, Kind::Class { parent, .. } if has_open_field(parent, &params, types))
}

fn generics(container: Option<&CsGenericContainer>) -> Vec<String> {
    container.into_iter().flat_map(|c| c.just_names().cloned()).collect()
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
        CsValue::String(s) => format!("{:?}", s.replace("\\\\", "\\")),
        CsValue::Char(c) => format!("'{c}'"),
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
    use brocolib::global_metadata::GenericParameterIndex;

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
        assert_eq!(fields_at(&bool_at(0xa1), 0xa1..0xa8), Some(0xa1));
        assert_eq!(fields_at(&bool_at(0xa4), 0xa1..0xa8), Some(0xa4));
        assert_eq!(fields_at(&bool_at(0xa8), 0xa1..0xa8), None);
        assert_eq!(fields_at(&bool_at(0xa8), 0xa8..0xa8), None);
        let open = field(ResolvedTypeData::GenericArg(GenericParameterIndex::new(0), 0), 0xa8);
        assert_eq!(fields_at(&open, 0xa1..0xa8), Some(0xa1));
    }

    #[test]
    fn literals() {
        for (value, expected) in [
            (CsValue::I32(-5), "-5i32"),
            (CsValue::F32(1.0), "1f32"),
            (CsValue::F32(0.1), "0.1f32"),
            (CsValue::F32(f32::NAN), "f32::NAN"),
            (CsValue::F64(f64::NEG_INFINITY), "f64::NEG_INFINITY"),
            (CsValue::String("a\"b".into()), r#""a\"b""#),
            (CsValue::Null, "Default::default()"),
        ] {
            assert_eq!(literal(&value).unwrap(), expected);
        }
    }
}
