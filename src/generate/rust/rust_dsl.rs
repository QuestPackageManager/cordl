//! Prints a [`RustType`] as one `cordl_type!` call. The macro is in
//! `cordl_internals_rs/glue/dsl.rs`, which documents the syntax.

use std::fmt::{self, Display, Formatter, Write};

use itertools::Itertools;
use proc_macro2::{Spacing, TokenStream, TokenTree};
use quote::ToTokens;

use super::{
    rust_members::{MethodKind, RustMethod, Visibility},
    rust_type::RustType,
};

/// Displays a type as its `cordl_type!` call.
pub struct Dsl<'a>(pub &'a RustType);

impl Display for Dsl<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let ty = self.0;
        writeln!(f, "#[cfg(feature = {:?})]", ty.def_feature)?;
        writeln!(f, "cordl_type! {{")?;
        match ty.is_enum_type {
            true => write_enum(f, ty)?,
            false => write_type(f, ty)?,
        }
        writeln!(f, "}}")
    }
}

fn write_enum(f: &mut Formatter<'_>, ty: &RustType) -> fmt::Result {
    let (namespace, name) = ty.cs_lookup_names();
    let repr = ty.backing_type_enum.as_ref().ok_or(fmt::Error)?;
    writeln!(f, "    #[il2cpp({namespace:?}, {name:?})]")?;
    let header = format!("enum {}: {}", ty.rs_name_with_generics(), repr.name);
    if ty.constants.is_empty() {
        return writeln!(f, "    {header} {{}}");
    }
    writeln!(f, "    {header} {{")?;
    for c in &ty.constants {
        writeln!(f, "        {} = {},", c.name, tokens(&c.value))?;
    }
    writeln!(f, "    }}")
}

fn write_type(f: &mut Formatter<'_>, ty: &RustType) -> fmt::Result {
    let (namespace, name) = ty.cs_lookup_names();
    writeln!(f, "    #[il2cpp({namespace:?}, {name:?}, feature = {:?})]", ty.impl_feature)?;

    let name = ty.rs_name_with_generics();
    match &ty.parent {
        _ if ty.is_interface => write!(f, "    interface {name}")?,
        Some(parent) => {
            write!(f, "    class {name}: {}", tokens(&parent.ty.to_type_path_token()))?;
            if let Some(offset) = parent.fields_at {
                write!(f, ", fields_at = {offset:#x}")?;
            }
        }
        None => {
            write!(f, "    struct {name}")?;
            if let Some(packed) = ty.packed {
                write!(f, ", packed = {packed}")?;
            }
        }
    }
    let sections = [
        section("implements", ty.interfaces.iter().map(|i| tokens(i) + ",").sorted()),
        section(
            "fields",
            ty.fields.iter().map(|field| {
                let vis = match field.visibility {
                    Visibility::Public => "pub ",
                    Visibility::Private => "",
                };
                format!("{vis}{}: {},", field.name, tokens(&field.field_type))
            }),
        ),
        section(
            "consts",
            ty.constants.iter().sorted_by(|a, b| a.name.cmp(&b.name)).map(|c| {
                format!("{}: {} = {};", c.name, tokens(&c.field_type), tokens(&c.value))
            }),
        ),
        section(
            "types",
            ty.nested_types.iter().sorted_by(|a, b| a.name.cmp(&b.name)).flat_map(|n| {
                let vis = match n.visibility {
                    Visibility::Public => "pub ",
                    Visibility::Private => "",
                };
                [
                    format!("#[cfg(feature = {:?})]", n.feature),
                    format!("{vis}{}{} = {};", n.name, generics(&n.generics), tokens(&n.target)),
                ]
            }),
        ),
        section(
            "methods",
            ty.methods.iter().sorted_by(|a, b| a.name.cmp(&b.name)).map(method),
        ),
    ];
    let body = sections.concat();
    match body.is_empty() {
        true => writeln!(f, " {{}}"),
        false => writeln!(f, " {{\n{body}    }}"),
    }
}

/// `name { .. }` with one line for each item, or nothing without items.
fn section(name: &str, lines: impl Iterator<Item = String>) -> String {
    let mut out = String::new();
    for line in lines {
        if out.is_empty() {
            out = format!("        {name} {{\n");
        }
        writeln!(out, "            {line}").unwrap();
    }
    if !out.is_empty() {
        out += "        }\n";
    }
    out
}

/// One line of `methods`, such as `virtual(4) fn Dispose();`.
fn method(m: &RustMethod) -> String {
    let kind = match m.kind {
        MethodKind::Instance => "inst".to_owned(),
        MethodKind::Static => "static".to_owned(),
        MethodKind::Virtual { slot } => format!("virtual({slot})"),
        MethodKind::Constructor => "ctor".to_owned(),
    };
    let params = m
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, tokens(&p.param_type)))
        .join(", ");
    let ret = match &m.return_type {
        Some(ty) => format!(" -> {}", tokens(ty)),
        None => String::new(),
    };
    // A constructor is always looked up as `.ctor`.
    let cs_name = match m.kind != MethodKind::Constructor && m.cs_name != m.name {
        true => format!(" = {:?}", m.cs_name),
        false => String::new(),
    };
    format!("{kind} fn {}{}({params}){ret}{cs_name};", m.name, generics(&m.generics))
}

/// `<T, U>`, or nothing without generics.
pub fn generics(names: &[String]) -> String {
    match names.is_empty() {
        true => String::new(),
        false => format!("<{}>", names.join(", ")),
    }
}

/// Prints tokens the way they are written by hand, without the space around
/// each one that `TokenStream` prints.
fn tokens(tokens: &impl ToTokens) -> String {
    fn write(out: &mut String, stream: TokenStream) {
        // Whether the last token would run into a word after it.
        let mut after_word = false;
        for token in stream {
            let is_word = matches!(token, TokenTree::Ident(_) | TokenTree::Literal(_));
            if after_word && is_word {
                out.push(' ');
            }
            after_word = is_word;
            match token {
                TokenTree::Group(group) => {
                    let (open, close) = match group.delimiter() {
                        proc_macro2::Delimiter::Parenthesis => ("(", ")"),
                        proc_macro2::Delimiter::Brace => ("{", "}"),
                        proc_macro2::Delimiter::Bracket => ("[", "]"),
                        proc_macro2::Delimiter::None => ("", ""),
                    };
                    out.push_str(open);
                    write(out, group.stream());
                    out.push_str(close);
                }
                TokenTree::Punct(p) => {
                    out.push(p.as_char());
                    if p.as_char() == ',' && p.spacing() == Spacing::Alone {
                        out.push(' ');
                    }
                }
                word => write!(out, "{word}").unwrap(),
            }
        }
    }
    let mut out = String::new();
    write(&mut out, tokens.to_token_stream());
    out
}
