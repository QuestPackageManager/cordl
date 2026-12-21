use brocolib::runtime_metadata::{Il2CppType, Il2CppTypeEnum};
use itertools::Itertools;
use quote::{ToTokens, format_ident};
use syn::parse_quote;

use crate::{
    data::type_resolver::{ResolvedTypeData, TypeUsage},
    generate::{
        cs_members::{CsField, CsValue},
        metadata::CordlMetadata,
        offsets,
        type_extensions::{TypeDefinitionExtensions, TypeDefinitionIndexExtensions},
    },
};

use super::{
    config::RustGenerationConfig,
    rust_members::{
        ConstRustField, RustField, Visibility,
    },
    rust_name_resolver::RustNameResolver,
    rust_type::RustType,
};

/// Adds the fields of a class or an enum.
pub(crate) fn handle_referencetype_fields(
    cpp_type: &mut RustType,
    fields: &[CsField],
    name_resolver: &RustNameResolver,
    config: &RustGenerationConfig,
) {
    for field in fields {
        let field = make_rust_field(cpp_type, field, name_resolver, config);
        cpp_type.fields.push(field);
    }
}

/// Adds the fields of a struct, and what Rust needs to give it the size and
/// alignment it has in IL2CPP.
pub(crate) fn handle_valuetype_fields(
    cpp_type: &mut RustType,
    fields: &[CsField],
    name_resolver: &RustNameResolver,
    config: &RustGenerationConfig,
) {
    let metadata = name_resolver.cordl_metadata;
    let t = cpp_type.self_tag.get_tdi().get_type_definition(metadata.metadata);
    let info = cpp_type.size_info.as_ref().expect("struct without a size");
    // Even a struct without fields takes a byte.
    let size = info.instance_size.max(1) as usize;
    let alignment = info.minimum_alignment;

    // TODO: accessors for the fields, which can overlap.
    if t.is_explicit_layout() {
        cpp_type.fields.push(padding_field(size, alignment));
        return;
    }

    let field_alignment =
        |f: &CsField| offsets::get_il2cpptype_sa(metadata, field_type(metadata, f), None).alignment;
    cpp_type.packed = info.packing.filter(|_| {
        // Packing changes nothing for fields that are no more aligned than it.
        fields.iter().any(|f| field_alignment(f) > alignment)
    });

    // C# can set the size of a struct, such as for a `fixed` buffer, which
    // has a field for only its first element.
    let end = fields
        .iter()
        .filter_map(|f| Some(f.offset? as usize + f.size))
        .max()
        .unwrap_or(0);
    let missing = (end.next_multiple_of(alignment.max(1) as usize) < size).then(|| size - end);

    handle_referencetype_fields(cpp_type, fields, name_resolver, config);
    cpp_type.fields.extend(missing.map(|missing| padding_field(missing, 1)));
}

/// Bytes that have no field of their own.
fn padding_field(size: usize, alignment: u8) -> RustField {
    RustField {
        name: format_ident!("__cordl_padding"),
        field_type: padding(size, alignment),
        visibility: Visibility::Private,
    }
}

/// `size` bytes with an alignment, which quest_hook's `ValueTypePadding` lacks.
fn padding(size: usize, alignment: u8) -> syn::Type {
    let align_as = format_ident!("u{}", alignment.max(1) as u32 * 8);
    let size = proc_macro2::Literal::usize_unsuffixed(size);
    parse_quote!(crate::__cordl::Padding<#size, #align_as>)
}

fn field_type<'a>(metadata: &'a CordlMetadata, f: &CsField) -> &'a Il2CppType {
    &metadata.metadata_registration.types[f.field_ty.ty]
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

fn make_rust_field(
    cpp_type: &mut RustType,
    f: &CsField,
    name_resolver: &RustNameResolver<'_, '_>,
    config: &RustGenerationConfig,
) -> RustField {
    assert!(f.instance && !f.is_const, "Static field not allowed!");

    let resolved = name_resolver.resolve_name(cpp_type, &f.field_ty, TypeUsage::Field, false, false);
    let field_type = if f.field_ty.data == ResolvedTypeData::Primitive(Il2CppTypeEnum::Char) {
        // A C# `char` is a UTF-16 code unit. Rust's has 4 bytes.
        parse_quote!(u16)
    } else if resolved.is_opaque && resolved.name == "ValueTypePadding" {
        let metadata = name_resolver.cordl_metadata;
        let sa = offsets::get_il2cpptype_sa(metadata, field_type(metadata, f), None);
        padding(sa.size, sa.alignment)
    } else {
        resolved.wrap_by_gc().to_type_token()
    };

    RustField {
        name: format_ident!("{}", config.name_rs(&f.name)),
        field_type,
        visibility: Visibility::Public,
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
