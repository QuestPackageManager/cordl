use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use itertools::Itertools;
use log::{info, trace};
use walkdir::WalkDir;

use crate::generate::{
    cs_context_collection::TypeContextCollection,
    cs_type::CsType,
    cs_type_tag::CsTypeTag,
    metadata::CordlMetadata,
    rust::{
        rust_members::RustFeature,
        rust_type::{CustomArc, RustTypeRequirement},
    },
};

use super::{
    config::RustGenerationConfig,
    rust_context::{RustContext, module_path_of_file},
    rust_name_resolver::RustNameResolver,
    rust_type::RustType,
};

#[derive(Default)]
pub struct RustContextCollection {
    // Should always be a TypeDefinitionIndex
    all_contexts: HashMap<CsTypeTag, RustContext>,
    pub alias_context: HashMap<CsTypeTag, CsTypeTag>,
    filled_types: HashSet<CsTypeTag>,
    filling_types: HashSet<CsTypeTag>,
    borrowing_types: HashSet<CsTypeTag>,
}

impl RustContextCollection {
    pub fn from_cs_collection(
        collection: TypeContextCollection,
        metadata: &CordlMetadata,
        config: &RustGenerationConfig,
    ) -> RustContextCollection {
        let mut rs_collection = RustContextCollection::default();

        info!("Making RustContextCollection from TypeContextCollection");
        for (tag, context) in collection.get() {
            rs_collection
                .all_contexts
                .insert(*tag, RustContext::make(*tag, context, metadata, config));
        }
        rs_collection.alias_context = collection.alias_context;

        info!("Filling typedefs in RustContextCollection");
        for (_, context) in collection.all_contexts {
            for (tag, cs_type) in context.typedef_types {
                rs_collection.fill(tag, cs_type, metadata, config);
            }
        }

        rs_collection
    }

    fn do_fill_rust_type(
        &mut self,
        rs_type: &mut RustType,
        cs_type: CsType,
        metadata: &CordlMetadata,
        config: &RustGenerationConfig,
    ) {
        let tag = rs_type.self_tag;

        if self.filled_types.contains(&tag) {
            return;
        }
        if self.filling_types.contains(&tag) {
            panic!("Currently filling type {tag:?}, cannot fill")
        }

        // Move ownership to local
        self.filling_types.insert(tag);

        let name_resolver = RustNameResolver {
            cordl_metadata: metadata,
            collection: self,
            config,
        };

        rs_type.fill(cs_type, &name_resolver, config);

        self.filled_types.insert(tag);
        self.filling_types.remove(&tag.clone());
    }

    pub fn fill(
        &mut self,
        type_tag: CsTypeTag,
        cs_type: CsType,
        metadata: &CordlMetadata,
        config: &RustGenerationConfig,
    ) {
        let context_tag = self.get_context_root_tag(type_tag);

        if self.filled_types.contains(&type_tag) {
            return;
        }

        if self.borrowing_types.contains(&context_tag) {
            panic!("Borrowing context {context_tag:?}");
        }

        // Move ownership to local
        let rs_type_entry = self
            .all_contexts
            .get_mut(&context_tag)
            .expect("No rs context")
            .typedef_types
            .remove_entry(&type_tag);

        // In some occasions, the rsContext can be empty
        if let Some((_t, mut rs_type)) = rs_type_entry {
            self.do_fill_rust_type(&mut rs_type, cs_type, metadata, config);

            // Move ownership back up
            self.all_contexts
                .get_mut(&context_tag)
                .expect("No rs context")
                .insert_rust_type(rs_type);
        }
    }

    ///
    /// By default will only look for nested types of the context, ignoring other rsTypes
    ///
    pub fn get_rust_type(&self, ty: CsTypeTag) -> Option<&RustType> {
        let context_root_tag = self.get_context_root_tag(ty);

        self.get_context(context_root_tag)
            .and_then(|c| c.get_types().get(&ty))
    }

    ///
    /// By default will only look for nested types of the context, ignoring other rsTypes
    ///
    pub fn get_rs_type_mut(&mut self, ty: CsTypeTag) -> Option<&mut RustType> {
        let context_root_tag = self.get_context_root_tag(ty);

        self.get_context_mut(context_root_tag)
            .and_then(|c| c.get_types_mut().get_mut(&ty))
    }

    pub fn borrow_rs_type<F>(&mut self, ty: CsTypeTag, func: F)
    where
        F: Fn(&mut Self, RustType) -> RustType,
    {
        let context_ty = self.get_context_root_tag(ty);
        if self.borrowing_types.contains(&context_ty) {
            panic!("Already borrowing this context!");
        }

        let context = self.all_contexts.get_mut(&context_ty).unwrap();

        // TODO: Needed?
        // self.borrowing_types.insert(context_ty);

        // search in root
        // clone to avoid failing il2rs_name
        let Some(declaring_rs_type) = context.typedef_types.get(&ty).cloned() else {
            panic!("No type {context_ty:#?} found!")
        };
        let _old_tag = declaring_rs_type.self_tag;
        let new_rs_ty = func(self, declaring_rs_type);

        let context = self.all_contexts.get_mut(&context_ty).unwrap();

        context.insert_rust_type(new_rs_ty);

        self.borrowing_types.remove(&context_ty);
    }

    pub fn get_context(&self, type_tag: CsTypeTag) -> Option<&RustContext> {
        let context_tag = self.get_context_root_tag(type_tag);
        if self.borrowing_types.contains(&context_tag) {
            panic!("Borrowing this context! {context_tag:?}");
        }
        self.all_contexts.get(&context_tag)
    }
    pub fn get_context_mut(&mut self, type_tag: CsTypeTag) -> Option<&mut RustContext> {
        let context_tag = self.get_context_root_tag(type_tag);
        if self.borrowing_types.contains(&context_tag) {
            panic!("Borrowing this context! {context_tag:?}");
        }
        self.all_contexts
            .get_mut(&self.get_context_root_tag(context_tag))
    }

    pub fn get_context_root_tag(&self, ty: CsTypeTag) -> CsTypeTag {
        self.alias_context
            .get(&ty)
            .cloned()
            // .map(|t| self.get_context_root_tag(*t))
            .unwrap_or(ty)
    }

    pub(crate) fn get(&self) -> &HashMap<CsTypeTag, RustContext> {
        &self.all_contexts
    }
    pub(crate) fn get_mut(&mut self) -> &mut HashMap<CsTypeTag, RustContext> {
        &mut self.all_contexts
    }

    // Assemblies can repeat a namespace and type name. Rust only has one
    // module at that path. Use the first definition in metadata order for
    // both the file and its Cargo features, regardless of HashMap order.
    fn output_contexts(&self) -> impl Iterator<Item = &RustContext> {
        self.all_contexts
            .iter()
            .sorted_by_key(|(tag, _)| **tag)
            .map(|(_, context)| context)
            .unique_by(|context| &context.fundamental_path)
    }

    pub fn write_all(&self, config: &RustGenerationConfig) -> color_eyre::Result<()> {
        let amount = self.all_contexts.len() as f64;
        self.output_contexts().enumerate().try_for_each(|(i, c)| {
            trace!(
                "Writing {:.4}% ({}/{}) {}",
                (i as f64 / amount * 100.0),
                i,
                amount,
                c.fundamental_path.display(),
            );
            c.write(config)
        })
    }

    /// Writes the Cargo.toml file with all features
    pub fn write_feature_block(&self, config: &RustGenerationConfig) -> color_eyre::Result<()> {
        fn get_dependencies<'a>(
            iter: impl Iterator<Item = &'a RustTypeRequirement>,
            this: &RustContextCollection,
            t_self_tag: &CsTypeTag,
        ) -> Vec<CustomArc<RustFeature>> {
            iter.filter(|o| ***o != *t_self_tag)
                .filter_map(|req| {
                    let t = this.get_rust_type(**req)?;

                    // Skip compiler generated types
                    if t.is_compiler_generated {
                        return None;
                    }

                    match req {
                        RustTypeRequirement::Definition(_) => t.self_def_feature.clone(),
                        RustTypeRequirement::Implementation(_) => t.self_impl_feature.clone(),
                    }
                })
                .collect_vec()
        }

        // Group each rust type to its list of dependencies
        let dependency_graph: Vec<(&RustType, &RustContext, (Vec<_>, Vec<_>))> = self
            .output_contexts()
            // each context has types
            .flat_map(|c| c.typedef_types.values().map(move |t| (c, t)))
            // filter out types that have no feature
            .filter(|(_, t)| t.self_def_feature.is_some() && t.self_impl_feature.is_some())
            .filter(|(_, t)| !t.is_compiler_generated)
            .map(|(c, t)| {
                let def_dependencies = get_dependencies(
                    t.requirements.get_def_dependencies().iter(),
                    self,
                    &t.self_tag,
                );
                let impl_dependencies = get_dependencies(
                    t.requirements.get_impl_dependencies().iter(),
                    self,
                    &t.self_tag,
                );

                (t, c, (def_dependencies, impl_dependencies))
            })
            .collect();

        // Each namespace module and each type's file is compiled only with
        // its `ns_` feature. A type's def feature turns on the one of its
        // file, which turns on its namespace's, and so on up.
        let namespace_features = self
            .gated_modules(config)
            .into_iter()
            .map(|module| {
                let parent = module
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(namespace_feature);
                (namespace_feature(&module), parent.into_iter().collect_vec())
            })
            .collect_vec();

        let type_features: HashSet<&str> = dependency_graph
            .iter()
            .flat_map(|(t, _, _)| [&t.self_def_feature, &t.self_impl_feature])
            .flatten()
            .map(|f| f.name.as_str())
            .collect();
        if let Some((name, _)) = namespace_features
            .iter()
            .find(|(name, _)| type_features.contains(name.as_str()))
        {
            color_eyre::eyre::bail!("namespace feature {name} has the name of a type feature");
        }

        // get def features
        // def features depend on def requirements and their file's namespace
        let def_feature_block = dependency_graph
            // combine all features with same name that somehow exist
            .iter()
            .map(|(t, c, (def_features, _))| {
                let feature_name = t.self_def_feature.as_ref().unwrap().name.clone();
                let namespace = c.module_path(config).map(|p| namespace_feature(&p));
                let dependencies = def_features
                    .iter()
                    .map(|f| f.name.clone())
                    .chain(namespace)
                    .collect_vec();
                (feature_name, dependencies)
            })
            .collect_vec();

        // make each impl feature depend on its def feature and its impl features
        // impl features depend on def of itself and its impl requirements
        let impl_feature_block = dependency_graph
            .into_iter()
            .filter_map(|(t, _, (_, impl_features))| -> Option<_> {
                // add the def feature as a dependency
                let impl_features = std::iter::once(t.self_def_feature.clone()?)
                    .chain(impl_features)
                    .map(|f| f.name.clone())
                    .collect_vec();

                let name = t.self_impl_feature.as_ref()?.name.clone();

                Some((name, impl_features))
            })
            .collect_vec();

        // combine
        let feature_blocks = def_feature_block
            .into_iter()
            .chain(impl_feature_block)
            .unique_by(|(name, _)| name.clone())
            .chain(namespace_features)
            .map(|(name, dependencies)| {
                let formatted_dependencies = dependencies
                    .into_iter()
                    .map(|s| format!("\"{s}\""))
                    .unique()
                    // Sort so things don't break git diffs
                    .sorted()
                    .join(", ");
                format!("\"{}\" = [{}]", name, formatted_dependencies)
            })
            .unique()
            // Sort so things don't break git diffs
            .sorted()
            .join("\n");

        #[cfg(feature = "il2cpp_v39")]
        let version = "il2cpp_v39";
        #[cfg(feature = "il2cpp_v31")]
        let version = "il2cpp_v31";
        #[cfg(feature = "il2cpp_v29")]
        let version = "il2cpp_v29";
        let cargo_config = include_str!("../../../cordl_internals_rs/Cargo_template.toml")
            .replace("#il2cpp_version", version)
            .replace("#cordl_features", &feature_blocks);
        std::fs::write(
            config.cargo_config.with_file_name("rust-toolchain.toml"),
            include_str!("../../../cordl_internals_rs/rust-toolchain.toml"),
        )?;

        let mut file = File::create(&config.cargo_config)?;
        file.write_all(cargo_config.as_bytes())?;

        Ok(())
    }

    /// The module paths that get an `ns_` feature: the file of each type
    /// that has features, and every namespace above it. A file with no such
    /// type is never gated.
    fn gated_modules(&self, config: &RustGenerationConfig) -> HashSet<PathBuf> {
        self.output_contexts()
            .filter(|c| {
                c.typedef_types
                    .values()
                    .any(|t| !t.is_compiler_generated && t.self_def_feature.is_some())
            })
            .filter_map(|c| c.module_path(config))
            .flat_map(|module| {
                module
                    .ancestors()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .collect_vec()
            })
            .collect()
    }

    pub fn write_namespace_modules(&self, config: &RustGenerationConfig) -> color_eyre::Result<()> {
        info!("Writing namespace modules!");

        /// Writes the `mod` lines of `dir`'s module file, and those of its
        /// subdirectories.
        ///
        /// Each line is gated by a feature: rust-analyzer loads every file a
        /// `mod` line names, even if `cfg` removes all of its items, and
        /// runs out of memory on the whole crate.
        fn make_mod_dir(
            root: &Path,
            dir: &Path,
            name: &str,
            gated: &HashSet<PathBuf>,
        ) -> Result<(), color_eyre::eyre::Error> {
            if !dir.exists() {
                return Ok(());
            }

            let mut modules_paths = WalkDir::new(dir)
                .max_depth(1)
                .min_depth(1)
                .into_iter()
                .map(|c| c.map(|entry| entry.into_path()))
                .collect::<walkdir::Result<Vec<_>>>()?;

            // Sort so things don't break git diffs
            modules_paths.sort();

            if modules_paths.is_empty() {
                return Ok(());
            }

            let mod_path = dir.join(name).with_extension("rs");
            let mod_file = File::options()
                .truncate(false)
                .append(true)
                .create(true)
                .open(&mod_path)?;
            let mut buf_writer = BufWriter::new(mod_file);

            for module in &modules_paths {
                if module == dir || *module == mod_path {
                    continue;
                }

                if !module.exists() {
                    continue;
                }

                let file_stem = module.file_stem().unwrap().to_string_lossy();

                if module.is_dir() {
                    make_mod_dir(root, module, "mod.rs", gated)?;
                    writeln!(buf_writer, "// namespace {};", file_stem)?;
                    // A namespace without a feature holds only types that
                    // are never compiled, but keep it to be safe.
                    let cfg = module.strip_prefix(root).ok().and_then(|m| cfg_feature(gated, m));
                    if let Some(cfg) = cfg {
                        writeln!(buf_writer, "{cfg}")?;
                    }
                    writeln!(buf_writer, "pub mod {};", file_stem)?;
                } else if module.extension() == Some(OsStr::new("rs")) {
                    // A file with no gated type is always compiled.
                    let cfg = module
                        .strip_prefix(root)
                        .ok()
                        .and_then(|file| cfg_feature(gated, &module_path_of_file(file)));
                    writeln!(buf_writer, "// class {}; export all", file_stem)?;
                    if let Some(cfg) = &cfg {
                        writeln!(buf_writer, "{cfg}")?;
                    }
                    writeln!(buf_writer, "mod {};", file_stem)?;
                    if let Some(cfg) = &cfg {
                        writeln!(buf_writer, "{cfg}")?;
                    }
                    writeln!(buf_writer, "pub use {}::*;", file_stem)?;
                }
            }

            buf_writer.flush()?;

            Ok(())
        }

        let mod_file = File::options()
            .create(true)
            .append(true)
            .truncate(false)
            .open(config.source_path.join("lib.rs"))?;
        let mut buf_writer = BufWriter::new(mod_file);
        writeln!(
            buf_writer,
            "
        #![feature(inherent_associated_types)]

        #![allow(clippy::all)]
        #![allow(unused)]
        #![allow(non_snake_case)]
        #![allow(non_camel_case_types)]
        #![allow(non_upper_case_globals)]
        #![allow(non_ascii_idents)]
        #![allow(bad_style)]
        #![allow(clippy::module_name_repetitions)]
        #![allow(clippy::similar_names)]
        #![allow(clippy::enum_variant_names)]
        #![allow(clippy::large_enum_variant)]

        // Helpers and macros for the generated files. `#[macro_use]` must
        // come before the modules that use the macros.
        #[macro_use]
        mod __cordl;
"
        )?;
        buf_writer.flush()?;
        drop(buf_writer);

        let gated = self.gated_modules(config);
        make_mod_dir(&config.source_path, &config.source_path, "lib.rs", &gated)?;

        // Written after the walk above, which would otherwise list it.
        let glue_dir = config.source_path.join("__cordl");
        std::fs::create_dir_all(&glue_dir)?;
        for (name, contents) in [
            ("mod.rs", include_str!("../../../cordl_internals_rs/glue/mod.rs")),
            ("dev.rs", include_str!("../../../cordl_internals_rs/glue/dev.rs")),
            ("release.rs", include_str!("../../../cordl_internals_rs/glue/release.rs")),
        ] {
            std::fs::write(glue_dir.join(name), contents)?;
        }

        Ok(())
    }
}

/// The feature that compiles the module at `module`, a path relative to
/// the source root: a namespace such as `UnityEngine/UI`, or a type's file
/// such as `HMUI/AnimatedSwitchView`.
fn namespace_feature(module: &Path) -> String {
    let path = module
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .join("+");
    let path: String = path
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '.') {
            true => c,
            false => '_',
        })
        .collect();
    format!("ns_{path}")
}

/// `#[cfg(feature = "ns_...")]` for `module`, or `None` if it isn't gated.
fn cfg_feature(gated: &HashSet<PathBuf>, module: &Path) -> Option<String> {
    gated
        .contains(module)
        .then(|| format!("#[cfg(feature = \"{}\")]", namespace_feature(module)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use brocolib::global_metadata::TypeDefinitionIndex;

    #[test]
    fn module_features() {
        let file = Path::new("HMUI/AnimatedSwitchView_mod.rs");
        let module = module_path_of_file(file);
        assert_eq!(module, Path::new("HMUI/AnimatedSwitchView"));
        assert_eq!(namespace_feature(&module), "ns_HMUI+AnimatedSwitchView");
        assert_eq!(namespace_feature(Path::new("A b/C<1>")), "ns_A_b+C_1_");

        let gated = HashSet::from([PathBuf::from("HMUI"), module.clone()]);
        assert_eq!(
            cfg_feature(&gated, &module).as_deref(),
            Some(r#"#[cfg(feature = "ns_HMUI+AnimatedSwitchView")]"#)
        );
        assert_eq!(cfg_feature(&gated, Path::new("Other")), None);
    }

    #[test]
    fn duplicate_modules_use_metadata_order() {
        let mut collection = RustContextCollection::default();
        for index in [10, 3, 7] {
            let path = if index == 7 { "Other" } else { "Shared" };
            collection.all_contexts.insert(
                TypeDefinitionIndex::new(index).into(),
                RustContext {
                    fundamental_path: path.into(),
                    typedef_types: HashMap::new(),
                    typealias_types: HashSet::new(),
                },
            );
        }

        let mut contexts = collection.output_contexts();
        let first = &collection.all_contexts[&TypeDefinitionIndex::new(3).into()];
        assert!(std::ptr::eq(contexts.next().unwrap(), first));
        assert_eq!(
            contexts.next().unwrap().fundamental_path,
            std::path::Path::new("Other")
        );
        assert!(contexts.next().is_none());
    }
}
