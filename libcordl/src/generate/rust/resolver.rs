use ahash::AHashSet;
use brocolib::{global_metadata::GenericParameterIndex, runtime_metadata::Il2CppTypeEnum};
use color_eyre::eyre::{ContextCompat, Result, bail};
use itertools::Itertools;

use crate::{
    data::type_resolver::{ResolvedType, ResolvedTypeData},
    generate::{
        cs_type_tag::CsTypeTag, metadata::CordlMetadata, offsets,
        type_extensions::TypeDefinitionExtensions,
    },
};

use super::{
    names::{TypeNames, ident},
    types::RustTy,
};

/// Which feature of a type needs which feature of a type it refers to.
#[derive(Clone, Copy)]
pub enum Need {
    DefNeedsDef,
    DefNeedsImpl,
    ImplNeedsDef,
    ImplNeedsImpl,
}

impl Need {
    fn only_def(self) -> Self {
        match self {
            Self::DefNeedsImpl => Self::DefNeedsDef,
            Self::ImplNeedsImpl => Self::ImplNeedsDef,
            other => other,
        }
    }
}

/// Turns the C# types that one type refers to into Rust types, and collects
/// the features it needs for them.
pub struct Resolver<'a, 'b> {
    pub metadata: &'a CordlMetadata<'b>,
    pub names: &'a TypeNames,
    pub owner: CsTypeTag,
    pub def_needs: AHashSet<String>,
    pub impl_needs: AHashSet<String>,
}

impl Resolver<'_, '_> {
    pub fn resolve(&mut self, ty: &ResolvedType, need: Need) -> Result<RustTy> {
        use Il2CppTypeEnum::{Char, Object, String, Void};

        Ok(match &ty.data {
            ResolvedTypeData::Array(element) => {
                RustTy::runtime("Il2CppArray", vec![self.resolve(element, need)?]).gc()
            }
            ResolvedTypeData::RankedArray { element, rank } => {
                let rank = RustTy::plain(rank.to_string());
                RustTy::runtime("RankedArray", vec![self.resolve(element, need)?, rank]).gc()
            }
            ResolvedTypeData::ByRef(target) => {
                RustTy::runtime("ByRefMut", vec![self.resolve(target, need)?])
            }
            ResolvedTypeData::ByRefConst(target) => {
                RustTy::runtime("ByRef", vec![self.resolve(target, need)?])
            }
            ResolvedTypeData::Ptr(target) => {
                self.resolve(target, need)?;
                // TODO: a type for pointers
                RustTy::object().gc()
            }
            ResolvedTypeData::Type(tag) => self.definition(*tag, None, need)?,
            ResolvedTypeData::GenericInst(definition, args) => match definition.data {
                ResolvedTypeData::Type(tag) => self.definition(tag, Some(args), need)?,
                // It has no Rust type, so its arguments don't matter.
                _ => self.resolve(definition, need)?,
            },
            ResolvedTypeData::Blacklisted(tag) => self.opaque(*tag)?,
            ResolvedTypeData::GenericArg(index, _)
            | ResolvedTypeData::GenericMethodArg(_, index, _) => self.type_parameter(*index),
            ResolvedTypeData::Primitive(String) => RustTy::runtime("Il2CppString", vec![]).gc(),
            ResolvedTypeData::Primitive(Char) => RustTy::char(),
            ResolvedTypeData::Primitive(Object) => RustTy::object().gc(),
            ResolvedTypeData::Primitive(Void) => RustTy::runtime("Void", vec![]),
            ResolvedTypeData::Primitive(ty) => RustTy::plain(primitive(*ty)?),
        })
    }

    fn definition(
        &mut self,
        tag: CsTypeTag,
        args: Option<&Vec<(ResolvedType, bool)>>,
        need: Need,
    ) -> Result<RustTy> {
        let name = self.names.get(tag)?;
        if tag != self.owner {
            if name.is_hidden {
                return self.opaque(tag);
            }
            let (needs, feature) = match need {
                Need::DefNeedsDef => (&mut self.def_needs, &name.def_feature),
                Need::DefNeedsImpl => (&mut self.def_needs, &name.impl_feature),
                Need::ImplNeedsDef => (&mut self.impl_needs, &name.def_feature),
                Need::ImplNeedsImpl => (&mut self.impl_needs, &name.impl_feature),
            };
            needs.insert(feature.clone());
        }

        let ty = match args {
            None => name.to_ty(),
            Some(args) => RustTy::Named {
                path: name.path.clone(),
                args: args
                    .iter()
                    .map(|(arg, include)| {
                        self.resolve(arg, if *include { need } else { need.only_def() })
                    })
                    .try_collect()?,
            },
        };
        Ok(if name.is_reference { ty.gc() } else { ty })
    }

    /// Stands in for a type that has no Rust type.
    fn opaque(&self, tag: CsTypeTag) -> Result<RustTy> {
        let metadata = self.metadata.metadata;
        let definition = &metadata.global_metadata.type_definitions[tag.get_tdi()];
        if definition.is_enum_type() {
            let repr = definition
                .enum_backing_type(metadata)
                .with_context(|| format!("enum {tag:?} has no underlying type"))?;
            return Ok(RustTy::plain(primitive(repr.ty)?));
        }
        if definition.is_value_type() {
            let inst = tag.get_generic_inst(metadata);
            let args = inst.map(|inst| inst.types.as_slice());
            let size = offsets::get_size_info(tag.get_tdi(), args, self.metadata).instance_size;
            return Ok(RustTy::OpaqueValue { size });
        }
        Ok(RustTy::OpaqueObject)
    }

    fn type_parameter(&self, index: GenericParameterIndex) -> RustTy {
        let metadata = self.metadata.metadata;
        let parameter = &metadata.global_metadata.generic_parameters[index];
        RustTy::plain(ident(parameter.name(metadata)))
    }
}

pub fn primitive(ty: Il2CppTypeEnum) -> Result<&'static str> {
    Ok(match ty {
        Il2CppTypeEnum::I1 => "i8",
        Il2CppTypeEnum::I2 => "i16",
        Il2CppTypeEnum::I4 => "i32",
        Il2CppTypeEnum::I8 => "i64",
        Il2CppTypeEnum::U1 => "u8",
        Il2CppTypeEnum::U2 => "u16",
        Il2CppTypeEnum::U4 => "u32",
        Il2CppTypeEnum::U8 => "u64",
        Il2CppTypeEnum::R4 => "f32",
        Il2CppTypeEnum::R8 => "f64",
        Il2CppTypeEnum::Boolean => "bool",
        _ => bail!("{ty:?} is not a primitive type"),
    })
}
