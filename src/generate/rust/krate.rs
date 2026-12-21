//! Writes the files of the generated crate.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

use ahash::AHashSet;
use color_eyre::eyre::{ContextCompat, Result, ensure};
use itertools::{Itertools, chain};

use super::{model::RustType, names::namespace_feature};

/// Files of the crate that are the same for every game.
const STATIC_FILES: [(&str, &str); 5] = [
    (
        "rust-toolchain.toml",
        include_str!("../../../cordl_internals_rs/rust-toolchain.toml"),
    ),
    (
        "src/__cordl/mod.rs",
        include_str!("../../../cordl_internals_rs/glue/mod.rs"),
    ),
    (
        "src/__cordl/dsl.rs",
        include_str!("../../../cordl_internals_rs/glue/dsl.rs"),
    ),
    (
        "src/__cordl/dev.rs",
        include_str!("../../../cordl_internals_rs/glue/dev.rs"),
    ),
    (
        "src/__cordl/release.rs",
        include_str!("../../../cordl_internals_rs/glue/release.rs"),
    ),
];
const LIB: &str = include_str!("../../../cordl_internals_rs/lib_template.rs");
const CARGO: &str = include_str!("../../../cordl_internals_rs/Cargo_template.toml");

/// What the crate needs of `libil2cpp`: only the version, if possible.
#[cfg(feature = "il2cpp_v39")]
const IL2CPP_FEATURES: &str = r#""il2cpp_v39""#;
#[cfg(feature = "il2cpp_v31")]
const IL2CPP_FEATURES: &str = r#""il2cpp_v31""#;
// It has no copy of the v29 types, so bindgen has to make them.
#[cfg(feature = "il2cpp_v29")]
const IL2CPP_FEATURES: &str = r#""il2cpp_v29", "bindgen""#;

/// The types in each module, by its path (see `names::module_path`).
pub type Modules = BTreeMap<PathBuf, Vec<RustType>>;

pub fn write(root: &Path, modules: &Modules) -> Result<()> {
    let source = root.join("src");
    if source.exists() {
        fs::remove_dir_all(&source)?;
    }
    let gated = gated_modules(modules);
    let cargo_toml = (root.join("Cargo.toml"), cargo_toml(modules, &gated)?);

    let static_files = STATIC_FILES.map(|(path, contents)| (root.join(path), contents.to_owned()));
    // Printed one at a time, because together they are large.
    let type_files = modules.iter().map(|(module, types)| {
        let path = source.join(with_mod_suffix(module));
        // `__il` (libil2cpp) and the glue's helpers.
        (
            path,
            format!(
                "use crate::__cordl::prelude::*;\n{}",
                types.iter().format("")
            ),
        )
    });
    let module_files = module_files(modules.keys(), &gated)
        .into_iter()
        .map(|(path, contents)| (source.join(path), contents));

    for (path, contents) in chain!(static_files, type_files, module_files, [cargo_toml]) {
        fs::create_dir_all(path.parent().context("a file needs a directory")?)?;
        fs::write(path, contents)?;
    }
    Ok(())
}

/// The file of a module that holds types.
fn with_mod_suffix(module: &Path) -> PathBuf {
    let name = module.file_name().unwrap_or_default().to_string_lossy();
    module.with_file_name(format!("{name}_mod.rs"))
}

/// The modules that get a feature: each one with types, and the namespaces
/// it is in. rust-analyzer loads every file a `mod` line names, even if `cfg`
/// removes all its items, and runs out of memory on the whole crate.
fn gated_modules(modules: &Modules) -> AHashSet<&Path> {
    modules
        .iter()
        .filter(|(_, types)| !types.is_empty())
        .flat_map(|(module, _)| module.ancestors())
        .filter(|path| !path.as_os_str().is_empty())
        .collect()
}

/// `lib.rs`, and the `mod.rs` of each namespace, with a `mod` line for every
/// module in it.
fn module_files<'a>(
    modules: impl Iterator<Item = &'a PathBuf>,
    gated: &AHashSet<&Path>,
) -> BTreeMap<PathBuf, String> {
    // What each directory has, sorted by file name so that updates give small diffs.
    let mut directories: BTreeMap<&Path, BTreeMap<PathBuf, (&Path, bool)>> = BTreeMap::new();
    let mut add = |file: PathBuf, module: &'a Path, is_namespace| {
        let directory = module.parent().unwrap_or(Path::new(""));
        directories
            .entry(directory)
            .or_default()
            .insert(file, (module, is_namespace));
    };
    for module in modules {
        add(with_mod_suffix(module), module, false);
        for namespace in module
            .ancestors()
            .skip(1)
            .filter(|path| !path.as_os_str().is_empty())
        {
            add(namespace.to_owned(), namespace, true);
        }
    }

    let mut files = BTreeMap::new();
    for (directory, entries) in directories {
        let is_root = directory.as_os_str().is_empty();
        let mut contents = if is_root {
            LIB.to_owned()
        } else {
            String::new()
        };
        for (file, (module, is_namespace)) in entries {
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            // A module that has only compiler generated types has no feature.
            let cfg = match gated.contains(module) {
                true => format!("#[cfg(feature = \"{}\")]\n", namespace_feature(module)),
                false => String::new(),
            };
            match is_namespace {
                true => writeln!(contents, "// namespace {name};\n{cfg}pub mod {name};"),
                false => writeln!(
                    contents,
                    "// class {name}; export all\n{cfg}mod {name};\n{cfg}pub use {name}::*;"
                ),
            }
            .expect("writing to a string can't fail");
        }
        files.insert(
            directory.join(if is_root { "lib.rs" } else { "mod.rs" }),
            contents,
        );
    }
    files
}

fn cargo_toml(modules: &Modules, gated: &AHashSet<&Path>) -> Result<String> {
    // Sorted, so that updates give small diffs.
    let mut features: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (module, types) in modules {
        for ty in types {
            // The definition needs the module it is in, and the methods need
            // the definition.
            for (feature, needs, also) in [
                (
                    &ty.name.def_feature,
                    &ty.def_needs,
                    namespace_feature(module),
                ),
                (
                    &ty.name.impl_feature,
                    &ty.impl_needs,
                    ty.name.def_feature.clone(),
                ),
            ] {
                features
                    .entry(feature.clone())
                    .or_insert_with(|| needs.iter().cloned().chain([also]).collect());
            }
        }
    }
    for module in gated {
        let feature = namespace_feature(module);
        let parent = module
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        ensure!(
            !features.contains_key(&feature),
            "a type has the name of the feature {feature}"
        );
        features.insert(feature, parent.map(namespace_feature).into_iter().collect());
    }

    let features = features
        .iter()
        .map(|(name, needs)| {
            format!(
                "\"{name}\" = [{}]",
                needs.iter().map(|f| format!("\"{f}\"")).join(", ")
            )
        })
        .join("\n");
    Ok(CARGO
        .replace("#il2cpp_features", IL2CPP_FEATURES)
        .replace("#cordl_features", &features))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_files_have_gated_mod_lines() {
        let modules = [
            PathBuf::from("HMUI/UI/Image"),
            PathBuf::from("HMUI/_Module_"),
        ];
        let gated = ["HMUI/UI/Image", "HMUI/UI", "HMUI"].map(Path::new).into();
        let files = module_files(modules.iter(), &gated);

        let root = &files[Path::new("lib.rs")];
        assert!(root.starts_with(LIB));
        assert!(
            root.ends_with("// namespace HMUI;\n#[cfg(feature = \"ns_HMUI\")]\npub mod HMUI;\n")
        );
        assert_eq!(
            files[Path::new("HMUI/mod.rs")],
            "// namespace UI;\n#[cfg(feature = \"ns_HMUI+UI\")]\npub mod UI;\n\
             // class _Module__mod; export all\nmod _Module__mod;\npub use _Module__mod::*;\n"
        );
        let cfg = "#[cfg(feature = \"ns_HMUI+UI+Image\")]";
        assert_eq!(
            files[Path::new("HMUI/UI/mod.rs")],
            format!(
                "// class Image_mod; export all\n{cfg}\nmod Image_mod;\n{cfg}\npub use Image_mod::*;\n"
            )
        );
    }
}
