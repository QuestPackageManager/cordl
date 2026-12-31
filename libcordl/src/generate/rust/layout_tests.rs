//! Writes `layout-tests/`, a crate next to the bindings that checks their
//! layouts with `cargo test`.
//!
//! The expected numbers are the ones the game binary itself holds, not the
//! ones cordl calculates, so that a mistake in cordl fails the tests.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

use ahash::AHashMap;
use brocolib::{
    global_metadata::{Il2CppTypeDefinition, TypeDefinitionIndex},
    runtime_metadata::TypeData,
};
use color_eyre::eyre::Result;
use itertools::Itertools;
use log::warn;

use crate::generate::metadata::CordlMetadata;

use super::{
    krate::Modules,
    model::RustType,
    names::{TypeNames, ident},
};

const TYPES: &str = include_str!("../../../../cordl_internals_rs/layout_types.txt");
const CARGO: &str = include_str!("../../../../cordl_internals_rs/layout_tests/Cargo_template.toml");
const LIB: &str = include_str!("../../../../cordl_internals_rs/layout_tests/src/lib.rs");

struct WrittenTest {
    path: &'static str,
    contents: &'static str,
    /// The types it uses, and the fields of those that not every Unity
    /// version has. A game without one of them doesn't get the test.
    needs: &'static [(&'static str, &'static [&'static str])],
    /// Whether it expects fields in the tail padding of the parent.
    is_clang_only: bool,
}

const WRITTEN_TESTS: [WrittenTest; 6] = [
    WrittenTest {
        path: "tests/explicit_layout.rs",
        contents: include_str!("../../../../cordl_internals_rs/layout_tests/tests/explicit_layout.rs"),
        needs: &[("cordl_class_UnityEngine+Color32", &[])],
        is_clang_only: false,
    },
    WrittenTest {
        path: "tests/enums.rs",
        contents: include_str!("../../../../cordl_internals_rs/layout_tests/tests/enums.rs"),
        needs: &[
            ("cordl_class_System+DayOfWeek", &[]),
            ("cordl_class_UnityEngine+KeyCode", &[]),
        ],
        is_clang_only: false,
    },
    WrittenTest {
        path: "tests/generics.rs",
        contents: include_str!("../../../../cordl_internals_rs/layout_tests/tests/generics.rs"),
        needs: &[
            ("cordl_class_System+Collections+Generic+KeyValuePair_2", &[]),
            ("cordl_class_System+Collections+Generic+List_1", &[]),
            ("cordl_class_System+ValueTuple", &[]),
        ],
        is_clang_only: false,
    },
    WrittenTest {
        path: "tests/inheritance.rs",
        contents: include_str!("../../../../cordl_internals_rs/layout_tests/tests/inheritance.rs"),
        needs: &[("cordl_class_UnityEngine+UI+Image", &[])],
        is_clang_only: false,
    },
    WrittenTest {
        path: "tests/popup_field.rs",
        contents: include_str!("../../../../cordl_internals_rs/layout_tests/tests/popup_field.rs"),
        needs: &[
            ("cordl_class_System+Collections+Generic+KeyValuePair_2", &[]),
            ("cordl_class_UnityEngine+UIElements+BasePopupField_2", &["m_AutoCloseMenu"]),
            ("cordl_class_UnityEngine+UIElements+PopupField_1", &[]),
        ],
        is_clang_only: true,
    },
    WrittenTest {
        path: "tests/unwrap_promise.rs",
        contents: include_str!("../../../../cordl_internals_rs/layout_tests/tests/unwrap_promise.rs"),
        needs: &[
            ("cordl_class_System+Collections+Generic+KeyValuePair_2", &[]),
            ("cordl_class_System+Threading+Tasks+UnwrapPromise_1", &[]),
        ],
        is_clang_only: true,
    },
];

pub fn write(
    root: &Path,
    modules: &Modules,
    names: &TypeNames,
    metadata: &CordlMetadata,
) -> Result<()> {
    let types: AHashMap<&str, &RustType> =
        modules.values().flatten().map(|ty| (ty.name.path.as_str(), ty)).collect();
    let mut features: BTreeSet<&str> = BTreeSet::new();
    let mut tests = BTreeMap::new();
    for tdi in listed_types(metadata) {
        // Not every C# type has a Rust type.
        let Some(ty) = names.get(tdi.into()).ok().and_then(|name| types.get(name.path.as_str()))
        else {
            continue;
        };
        if let Some(test) = layout_test(names, metadata, tdi, ty) {
            features.insert(&ty.name.def_feature);
            tests.insert(&ty.name.def_feature, test);
        }
    }

    // An earlier run can have left tests that this game doesn't get.
    if root.join("tests").exists() {
        fs::remove_dir_all(root.join("tests"))?;
    }
    fs::create_dir_all(root.join("src"))?;
    fs::create_dir_all(root.join("tests"))?;
    fs::write(root.join("src/lib.rs"), LIB)?;
    let by_feature: AHashMap<&str, &RustType> =
        types.values().map(|ty| (ty.name.def_feature.as_str(), *ty)).collect();
    let is_missing = |(feature, fields): &&(&str, &[&str])| {
        by_feature.get(feature).is_none_or(|ty| {
            fields.iter().any(|field| ty.fields.iter().all(|f| f.name != *field))
        })
    };
    for test in WRITTEN_TESTS {
        if test.is_clang_only && metadata.is_msvc {
            continue;
        }
        if let Some((feature, fields)) = test.needs.iter().find(is_missing) {
            warn!("No {} for this game, which has no {feature} {}", test.path, fields.join(", "));
            continue;
        }
        fs::write(root.join(test.path), test.contents)?;
        features.extend(test.needs.iter().map(|(feature, _)| feature));
    }
    let features = features.iter().map(|f| format!("    {f:?},")).join("\n");
    fs::write(root.join("Cargo.toml"), CARGO.replace("#features", &features))?;
    let header = "//! Generated by cordl from the offset and size tables in the game binary.\n\n\
                  use layout_tests::layout;\n";
    let tests = std::iter::once(header).chain(tests.values().map(String::as_str)).join("\n");
    Ok(fs::write(root.join("tests/layouts.rs"), tests)?)
}

/// The types in `layout_types.txt` and the classes they inherit from.
fn listed_types(metadata: &CordlMetadata) -> BTreeSet<TypeDefinitionIndex> {
    let definitions = metadata.metadata.global_metadata.type_definitions.as_vec();
    let mut missing: BTreeSet<&str> = TYPES
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let mut found = BTreeSet::new();
    for (index, definition) in definitions.iter().enumerate() {
        // Assemblies can repeat a name. The first one is the one generated.
        if !missing.remove(definition.full_name(metadata.metadata, false).as_str()) {
            continue;
        }
        let mut next = Some(TypeDefinitionIndex::new(index as u32));
        while let Some(tdi) = next
            && found.insert(tdi)
        {
            next = parent(metadata, &definitions[tdi.index() as usize]);
        }
    }
    for name in missing {
        warn!("No type {name} for the layout tests in this game");
    }
    found
}

fn parent(metadata: &CordlMetadata, ty: &Il2CppTypeDefinition) -> Option<TypeDefinitionIndex> {
    let types = &metadata.metadata_registration.types;
    let mut parent = &types[metadata.parent_type_index(ty)?];
    if let TypeData::GenericClassIndex(index) = parent.data {
        parent = &types[metadata.metadata_registration.generic_classes[index].type_index];
    }
    match parent.data {
        TypeData::TypeDefinitionIndex(tdi) => Some(tdi),
        _ => None,
    }
}

/// The `layout!` call for a type, or `None` if the binary has no numbers for
/// it, as for a generic type.
fn layout_test(
    names: &TypeNames,
    metadata: &CordlMetadata,
    tdi: TypeDefinitionIndex,
    ty: &RustType,
) -> Option<String> {
    let definition = &metadata.metadata.global_metadata.type_definitions[tdi];
    let index = tdi.index() as usize;
    let sizes = metadata.metadata_registration.type_definition_sizes.as_ref()?;
    let offsets = metadata.metadata_registration.field_offsets.as_ref()?.get(index)?;
    let size = sizes.get(index)?.instance_size;
    if size == 0 || !ty.name.generics.is_empty() {
        return None;
    }
    // The tables count from the start of the boxed object.
    let header = match ty.name.is_reference {
        true => 0,
        false => metadata.object_size() as u32,
    };

    let path = |path: &str| path.replacen("crate", "bs_cordl", 1);
    let parent = parent(metadata, definition)
        // `System.Object` is written as libil2cpp's `Il2CppObject`.
        .filter(|parent| ty.name.is_reference && *parent != metadata.object_tdi)
        .and_then(|tdi| names.get(tdi.into()).ok())
        .filter(|parent| parent.generics.is_empty())
        .map_or_else(String::new, |parent| format!(" => {}", path(&parent.path)));

    let test_name = ty.name.impl_feature.to_lowercase().replace(['+', '-', '.'], "_");
    let class = definition.full_name(metadata.metadata, false);
    let mut test = String::new();
    writeln!(test, "layout! {{").unwrap();
    writeln!(test, "    fn {test_name}({class:?}): {}{parent} {{", path(&ty.name.path)).unwrap();
    writeln!(test, "        size = {:#x};", size - header).unwrap();
    for (field, offset) in definition.fields(metadata.metadata).iter().zip(offsets) {
        let name = ident(field.name(metadata.metadata));
        // Not the static fields, or the ones of a struct with an explicit
        // layout, which has accessors instead.
        if ty.fields.iter().any(|f| f.name == name) {
            writeln!(test, "        {name}: {:#x},", offset - header).unwrap();
        }
    }
    writeln!(test, "    }}\n}}").unwrap();
    Some(test)
}
