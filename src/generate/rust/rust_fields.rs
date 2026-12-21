use brocolib::{global_metadata::TypeDefinitionIndex, runtime_metadata::Il2CppTypeEnum};
use itertools::Itertools;
use log::warn;
use quote::{ToTokens, format_ident};
use syn::parse_quote;

use crate::{
    data::type_resolver::{ResolvedTypeData, TypeUsage},
    generate::{
        cs_members::{CsField, CsValue},
        metadata::CordlMetadata,
        type_extensions::{TypeDefinitionExtensions, TypeDefinitionIndexExtensions},
    },
};

/*
/// @brief Explicitly laid out type with union based offsets
union {


#pragma pack(push, tp, 1)
struct  {
/// @brief Padding field 0x0
 uint8_t  ___U0_padding[0x0];
/// @brief Field U0, offset: 0x0, size: 0x4, def value: None
 uint32_t  ___U0;
};
#pragma pack(pop, tp)
struct  {
/// @brief Padding field 0x0 for alignment
 uint8_t  ___U0_padding_forAlignment[0x0];
/// @brief Field U0, offset: 0x0, size: 0x4, def value: None
 uint32_t  ___U0_forAlignment;
};

#pragma pack(push, tp, 1)
struct  {
/// @brief Padding field 0x4
 uint8_t  ___U1_padding[0x4];
/// @brief Field U1, offset: 0x4, size: 0x4, def value: None
 uint32_t  ___U1;
};
#pragma pack(pop, tp)
struct  {
/// @brief Padding field 0x4 for alignment
 uint8_t  ___U1_padding_forAlignment[0x4];
/// @brief Field U1, offset: 0x4, size: 0x4, def value: None
 uint32_t  ___U1_forAlignment;
};
#pragma pack(push, tp, 1)
struct  {
/// @brief Padding field 0x8
 uint8_t  ___U2_padding[0x8];
/// @brief Field U2, offset: 0x8, size: 0x4, def value: None
 uint32_t  ___U2;
};
#pragma pack(pop, tp)
struct  {
/// @brief Padding field 0x8 for alignment
 uint8_t  ___U2_padding_forAlignment[0x8];
/// @brief Field U2, offset: 0x8, size: 0x4, def value: None
 uint32_t  ___U2_forAlignment;
};
#pragma pack(push, tp, 1)
struct  {
/// @brief Padding field 0x0
 uint8_t  ___ulo64LE_padding[0x0];
/// @brief Field ulo64LE, offset: 0x0, size: 0x8, def value: None
 uint64_t  ___ulo64LE;
};
#pragma pack(pop, tp)
struct  {
/// @brief Padding field 0x0 for alignment
 uint8_t  ___ulo64LE_padding_forAlignment[0x0];
/// @brief Field ulo64LE, offset: 0x0, size: 0x8, def value: None
 uint64_t  ___ulo64LE_forAlignment;
};
#pragma pack(push, tp, 1)
struct  {
/// @brief Padding field 0x8
 uint8_t  ___uhigh64LE_padding[0x8];
/// @brief Field uhigh64LE, offset: 0x8, size: 0x8, def value: None
 uint64_t  ___uhigh64LE;
};
#pragma pack(pop, tp)
struct  {
/// @brief Padding field 0x8 for alignment
 uint8_t  ___uhigh64LE_padding_forAlignment[0x8];
/// @brief Field uhigh64LE, offset: 0x8, size: 0x8, def value: None
 uint64_t  ___uhigh64LE_forAlignment;
};
};
*/

use super::{
    config::RustGenerationConfig,
    rust_members::{
        ConstRustField, RustField, Visibility,
    },
    rust_name_resolver::RustNameResolver,
    rust_type::RustType,
};

pub(crate) fn handle_valuetype_fields(
    cpp_type: &mut RustType,
    fields: &[CsField],
    name_resolver: &RustNameResolver,
    config: &RustGenerationConfig,
) {
    let metadata = name_resolver.cordl_metadata;
    let tdi = cpp_type.self_tag.get_tdi();
    // Value types only need getter fixes for explicit layout types
    let t = tdi.get_type_definition(metadata.metadata);

    // if no fields, skip
    if t.field_count == 0 {
        return;
    }

    // instance fields for explicit layout value types are special
    if t.is_explicit_layout() {
        // TODO: Figure out layouts for explicit layout types
        // let backing_fields = fields
        //     .iter()
        //     .map(|f| make_rust_field(cpp_type, &f, name_resolver, config))
        //     // .map(|mut f| {
        //     //     f.name = fixup_backing_field(&f.cpp_name);
        //     //     f
        //     // })
        //     .collect_vec();

        // handle_instance_fields(cpp_type, &backing_fields, metadata, tdi);
    }
    let backing_fields = fields
        .iter()
        .map(|f| make_rust_field(cpp_type, f, name_resolver, config))
        .collect_vec();

    handle_instance_fields(cpp_type, &backing_fields, fields, metadata, tdi);
}

pub(crate) fn handle_referencetype_fields(
    cpp_type: &mut RustType,
    fields: &[CsField],
    name_resolver: &RustNameResolver,
    config: &RustGenerationConfig,
) {
    let metadata = name_resolver.cordl_metadata;
    let tdi = cpp_type.self_tag.get_tdi();
    let t = tdi.get_type_definition(metadata.metadata);

    if t.is_explicit_layout() {
        warn!(
            "Reference type with explicit layout: {}",
            cpp_type.rs_name_components.combine_all()
        );
    }

    // if no fields, skip
    if t.field_count == 0 {
        return;
    }

    let backing_fields = fields
        .iter()
        .filter(|f| f.instance && !f.is_const)
        .map(|f| make_rust_field(cpp_type, f, name_resolver, config))
        // .map(|mut f| {
        //     f.cpp_name = fixup_backing_field(&f.cpp_name);
        //     f
        // })
        .collect_vec();

    handle_instance_fields(cpp_type, &backing_fields, fields, metadata, tdi);
}

/// Renders a [`CsValue`] as a Rust literal expression, for use as a const field's initializer.
fn cs_value_to_rust_expr(value: &CsValue) -> syn::Expr {
    match value {
        CsValue::String(s) => {
            let new_s = s.replace("\\\\", "\\");

            parse_quote! { #new_s }
        }
        CsValue::Char(c) => syn::parse_str(format!("'{}'", c).as_str()).unwrap(),
        CsValue::Bool(b) => parse_quote! { #b },
        CsValue::U8(u) => parse_quote! { #u },
        CsValue::U16(u) => parse_quote! { #u },
        CsValue::U32(u) => parse_quote! { #u },
        CsValue::U64(u) => parse_quote! { #u },
        CsValue::I8(i) => parse_quote! { #i },
        CsValue::I16(i) => parse_quote! { #i },
        CsValue::I32(i) => parse_quote! { #i },
        CsValue::I64(i) => parse_quote! { #i },
        CsValue::F32(f) => match f {
            f if f.is_finite() => parse_quote! { #f },
            f if f.is_infinite() => {
                if f.is_sign_positive() {
                    parse_quote! { f32::INFINITY }
                } else {
                    parse_quote! { f32::NEG_INFINITY }
                }
            }
            f if f.is_nan() => parse_quote! { f32::NAN },
            _ => panic!("Unexpected f32 value: {}", f),
        },
        CsValue::F64(f) => match f {
            f if f.is_finite() => parse_quote! { #f },
            f if f.is_infinite() => {
                if f.is_sign_positive() {
                    parse_quote! { f64::INFINITY }
                } else {
                    parse_quote! { f64::NEG_INFINITY }
                }
            }
            f if f.is_nan() => parse_quote! { f64::NAN },
            _ => panic!("Unexpected f64 value: {}", f),
        },
        CsValue::Null => parse_quote! { Default::default() },
        CsValue::Array(items) => {
            let elements = items.iter().map(cs_value_to_rust_expr);
            parse_quote! { [#(#elements),*] }
        }
        // CsType::default_value_blob (the only source of field/parameter default values,
        // which is what this renders) never produces these - they only come from decoded
        // custom attribute arguments, which aren't rendered as Rust code at all right now.
        CsValue::Type(_) | CsValue::Enum(_, _) => {
            unreachable!("{value:?} is not a valid field/parameter default value")
        }
    }
}

pub(crate) fn handle_const_fields(
    cpp_type: &mut RustType,
    fields: &[CsField],
    name_resolver: &RustNameResolver,
    config: &RustGenerationConfig,
) {
    let metadata = name_resolver.cordl_metadata;

    // if no fields, skip
    if fields.is_empty() {
        return;
    }

    let fields = fields
        .iter()
        .filter(|f| f.is_const)
        .filter_map(|field_info| {
            let f_resolved_type = &field_info.field_ty;
            let mut f_type = name_resolver
                .resolve_name(cpp_type, f_resolved_type, TypeUsage::Field, false, false)
                .to_type_token();
            let f_name = format_ident!("{}", config.name_rs(&field_info.name));

            if f_resolved_type.data == ResolvedTypeData::Primitive(Il2CppTypeEnum::String) {
                f_type = parse_quote!(&'static str);
            }

            // const fields with enum types not supported right now
            // TODO:
            if !cpp_type.is_enum_type && matches!(f_resolved_type.data, ResolvedTypeData::Type(_)) {
                return None;
            }
            let def_value = field_info.value.as_ref();

            let def_value = def_value.expect("Constant with no default value?");

            let rs_def_value: syn::Expr = cs_value_to_rust_expr(def_value);

            let cpp_field_template = ConstRustField {
                name: f_name,
                field_type: f_type,
                visibility: Visibility::Public,
                value: rs_def_value,
            };

            Some((cpp_field_template, field_info))
        })
        .sorted_by(|a, b| a.1.name.cmp(&b.1.name))
        .collect_vec();

    if cpp_type.is_enum_type {
        // enums cannot have multiple entries with the same value
        for f in fields
            .into_iter()
            .unique_by(|f| f.0.value.to_token_stream().to_string())
        {
            cpp_type.constants.push(f.0);
        }
    } else {
        for f in fields {
            cpp_type.constants.push(f.0);
        }
    }
}

fn handle_instance_fields(
    cpp_type: &mut RustType,
    fields: &[RustField],
    cs_fields: &[CsField],
    metadata: &CordlMetadata,
    tdi: TypeDefinitionIndex,
) {
    let t = tdi.get_type_definition(metadata.metadata);

    // if no fields, skip
    if t.field_count == 0 {
        return;
    }

    // let property_exists = |to_find: &str| cpp_type.fields.iter().any(|d| d.name == to_find);

    // explicit layout types are packed into single unions
    if t.is_explicit_layout() {
        // oh no! the fields are unionizing! don't tell elon musk!
        let last_field = cs_fields
            .iter()
            .filter(|t| t.offset.is_some())
            .max_by(|a, b| {
                let offset = a.offset.cmp(&b.offset);
                let size = a.size.cmp(&b.size);

                offset.then(size)
            });

        if let Some(last_field) = last_field {
            // make the type as big as it needs to be to match ABI
            let size = last_field.offset.unwrap() as usize + last_field.size;

            let size_field = RustField {
                name: format_ident!("padding"),
                field_type: parse_quote!(__il::ValueTypePadding<#size>),
                visibility: Visibility::Private,
                offset: 0,
            };

            cpp_type.fields.push(size_field);
        }

        // let u = pack_fields_into_single_union(fields);
        // cpp_type.fields.push(RustField {
        //     name: "explicit_layout".to_string(),
        //     field_type: RustItem::Union(u),
        //     visibility: Visibility::Private,
        //     offset: 0,
        // });
    } else {
        fields
            .iter()
            .cloned()
            .for_each(|member| cpp_type.fields.push(member));
    };
}

fn make_rust_field(
    cpp_type: &mut RustType,
    f: &CsField,
    name_resolver: &RustNameResolver<'_, '_>,
    config: &RustGenerationConfig,
) -> RustField {
    let field_type =
        name_resolver.resolve_name(cpp_type, &f.field_ty, TypeUsage::Field, false, false);

    assert!(f.instance && !f.is_const, "Static field not allowed!");

    RustField {
        name: format_ident!("{}", config.name_rs(&f.name)),
        field_type: field_type.wrap_by_gc().to_type_token(),
        visibility: Visibility::Public,
        offset: f.offset.unwrap_or_default(),
    }
}

#[test]
fn nan_preserves_constant_width() {
    for (value, ty) in [
        (CsValue::F32(f32::NAN), "f32"),
        (CsValue::F64(f64::NAN), "f64"),
    ] {
        let expr = cs_value_to_rust_expr(&value);
        assert_eq!(expr.to_token_stream().to_string(), format!("{ty} :: NAN"));
    }
}
