use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};

use color_eyre::eyre::bail;
use itertools::Itertools;
use log::{info, trace, warn};
use pathdiff::diff_paths;

use crate::generate::{
    cpp::cpp_members::CppTemplate, cs_context_collection::TypeContextCollection, cs_type::CsType, cs_type_tag::CsTypeTag, metadata::CordlMetadata,
};

unsafe impl Send for CsTypeTag {}
unsafe impl Send for CppContext {}

use super::{
    config::CppGenerationConfig, cpp_context::CppContext, cpp_members::CppInclude,
    cpp_name_resolver::CppNameResolver, cpp_type::CppType,
};

#[derive(Default)]
pub struct CppContextCollection {
    // Should always be a TypeDefinitionIndex
    all_contexts: HashMap<CsTypeTag, CppContext>,
    pub alias_context: HashMap<CsTypeTag, CsTypeTag>,
    filled_types: HashSet<CsTypeTag>,
    filling_types: HashSet<CsTypeTag>,
    borrowing_types: HashSet<CsTypeTag>,
}

impl CppContextCollection {
    pub fn from_cs_collection(
        collection: TypeContextCollection,
        metadata: &CordlMetadata,
        config: &CppGenerationConfig,
    ) -> CppContextCollection {
        let mut cpp_collection = CppContextCollection::default();

        info!("Making CppContextCollection from TypeContextCollection");
        for (tag, context) in collection.get() {
            cpp_collection
                .all_contexts
                .insert(*tag, CppContext::make(*tag, context, metadata, config));
        }
        cpp_collection.alias_context = collection.alias_context;

        // Class-level generic parameters are deliberately left unconstrained (see
        // `CppType::cpp_template`'s assignment in `make_cpp_type`): a `requires` clause on a
        // class template is checked as soon as the template-id is *named*, not just when it's
        // instantiated. cordl's headers name generic types via forward-declared pointer
        // arguments all over the place (e.g. a property of type `WeakReference_1<Foo*>*` needs
        // only `Foo` forward declared) - `MARK_REF_T`/`MARK_VAL_T` for `Foo` isn't visible yet at
        // that point, so a class-level constraint fails to compile there even though no
        // incomplete type is ever actually used. Method/constructor-level constraints (built by
        // `CppTemplate::make_constrained` in `cpp_type.rs`) don't have this problem: those are
        // only checked where the method is actually called, by which point full includes are in
        // scope.
        // info!("Filling generic constraints in CppContextCollection");
        // for context in collection.all_contexts.values() {
        //     for (tag, cs_type) in &context.typedef_types {
        //         cpp_collection.fill_generic_constraints(*tag, cs_type, metadata);
        //     }
        // }

        info!("Filling typedefs in CppContextCollection");
        for (_, context) in collection.all_contexts {
            for (tag, cs_type) in context.typedef_types {
                cpp_collection.fill(tag, cs_type, metadata, config);
            }
        }

        cpp_collection
    }

    /// Rewrites a type's template with the constraints of its C# generic parameters
    fn fill_generic_constraints(
        &mut self,
        type_tag: CsTypeTag,
        cs_type: &CsType,
        metadata: &CordlMetadata,
        config: &CppGenerationConfig,
    ) {
        let Some(generic_container) = cs_type.generic_container.as_ref() else {
            return;
        };

        let context_tag = self.get_context_root_tag(type_tag);

        // Move ownership to local, the name resolver borrows the whole collection
        let Some(context) = self.all_contexts.get_mut(&context_tag) else {
            return;
        };
        // Blacklisted types live in typealias_types instead and have no template to constrain
        let Some((_, mut cpp_type)) = context.typedef_types.remove_entry(&type_tag) else {
            return;
        };

        let name_resolver = CppNameResolver {
            cordl_metadata: metadata,
            collection: self,
            config,
        };
        cpp_type.cpp_template = Some(CppTemplate::make_constrained(
            generic_container,
            &mut cpp_type,
            &name_resolver,
        ));

        // Move ownership back up
        self.all_contexts
            .get_mut(&context_tag)
            .expect("No cpp context")
            .insert_cpp_type(cpp_type);
    }

    fn do_fill_cpp_type(
        &mut self,
        cpp_type: &mut CppType,
        cs_type: CsType,
        metadata: &CordlMetadata,
        config: &CppGenerationConfig,
    ) {
        let tag = cpp_type.self_tag;

        if self.filled_types.contains(&tag) {
            return;
        }
        if self.filling_types.contains(&tag) {
            panic!("Currently filling type {tag:?}, cannot fill")
        }

        // Move ownership to local
        self.filling_types.insert(tag);

        let name_resolver = CppNameResolver {
            cordl_metadata: metadata,
            collection: self,
            config,
        };

        cpp_type.fill(cs_type, &name_resolver, config);

        self.filled_types.insert(tag);
        self.filling_types.remove(&tag.clone());
    }

    pub fn fill(
        &mut self,
        type_tag: CsTypeTag,
        cs_type: CsType,
        metadata: &CordlMetadata,
        config: &CppGenerationConfig,
    ) {
        let context_tag = self.get_context_root_tag(type_tag);

        if self.filled_types.contains(&type_tag) {
            return;
        }

        if self.borrowing_types.contains(&context_tag) {
            panic!("Borrowing context {context_tag:?}");
        }

        // Move ownership to local
        let cpp_type_entry = self
            .all_contexts
            .get_mut(&context_tag)
            .expect("No cpp context")
            .typedef_types
            .remove_entry(&type_tag);

        // In some occasions, the CppContext can be empty
        if let Some((_t, mut cpp_type)) = cpp_type_entry {
            self.do_fill_cpp_type(&mut cpp_type, cs_type, metadata, config);

            // Move ownership back up
            self.all_contexts
                .get_mut(&context_tag)
                .expect("No cpp context")
                .insert_cpp_type(cpp_type);
        }
    }

    ///
    /// By default will only look for nested types of the context, ignoring other CppTypes
    ///
    pub fn get_cpp_type(&self, ty: CsTypeTag) -> Option<&CppType> {
        let context_root_tag = self.get_context_root_tag(ty);

        self.get_context(context_root_tag)
            .and_then(|c| c.get_types().get(&ty))
    }

    ///
    /// By default will only look for nested types of the context, ignoring other CppTypes
    ///
    pub fn get_cpp_type_mut(&mut self, ty: CsTypeTag) -> Option<&mut CppType> {
        let context_root_tag = self.get_context_root_tag(ty);

        self.get_context_mut(context_root_tag)
            .and_then(|c| c.get_types_mut().get_mut(&ty))
    }

    pub fn borrow_cpp_type<F>(&mut self, ty: CsTypeTag, func: F)
    where
        F: Fn(&mut Self, CppType) -> CppType,
    {
        let context_ty = self.get_context_root_tag(ty);
        if self.borrowing_types.contains(&context_ty) {
            panic!("Already borrowing this context!");
        }

        let context = self.all_contexts.get_mut(&context_ty).unwrap();

        // TODO: Needed?
        // self.borrowing_types.insert(context_ty);

        // search in root
        // clone to avoid failing il2cpp_name
        let Some(declaring_cpp_type) = context.typedef_types.get(&ty).cloned() else {
            panic!("No type {context_ty:#?} found!")
        };
        let _old_tag = declaring_cpp_type.self_tag;
        let new_cpp_ty = func(self, declaring_cpp_type);

        let context = self.all_contexts.get_mut(&context_ty).unwrap();

        context.insert_cpp_type(new_cpp_ty);

        self.borrowing_types.remove(&context_ty);
    }

    pub fn get_context(&self, type_tag: CsTypeTag) -> Option<&CppContext> {
        let context_tag = self.get_context_root_tag(type_tag);
        if self.borrowing_types.contains(&context_tag) {
            panic!("Borrowing this context! {context_tag:?}");
        }
        self.all_contexts.get(&context_tag)
    }
    pub fn get_context_mut(&mut self, type_tag: CsTypeTag) -> Option<&mut CppContext> {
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

    pub(crate) fn get(&self) -> &HashMap<CsTypeTag, CppContext> {
        &self.all_contexts
    }
    pub(crate) fn get_mut(&mut self) -> &mut HashMap<CsTypeTag, CppContext> {
        &mut self.all_contexts
    }

    pub fn write_all(&self, config: &CppGenerationConfig) -> color_eyre::Result<()> {
        let contexts = self.contexts_by_path();

        let dropped = self.all_contexts.len() - contexts.len();
        if dropped > 0 {
            warn!("Skipped {dropped} types that have the same name as a type of another assembly");
        }

        let amount = contexts.len() as f64;
        contexts.into_iter().enumerate().try_for_each(|(i, c)| {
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

    /// The context to write to each path, in a stable order.
    ///
    /// Assemblies can have types with the same full name, such as `SR`, which have the same path.
    /// The first one that isn't empty is used, so that the output is the same on every run.
    fn contexts_by_path(&self) -> Vec<&CppContext> {
        self.all_contexts
            .iter()
            .sorted_by_key(|(tag, c)| (c.typedef_types.is_empty(), **tag))
            .map(|(_, c)| c)
            .unique_by(|c| &c.fundamental_path)
            .collect()
    }

    pub fn write_namespace_headers(&self, config: &CppGenerationConfig) -> color_eyre::Result<()> {
        self.all_contexts
            .iter()
            .into_group_map_by(|(_, c)| c.fundamental_path.parent())
            .into_iter()
            .try_for_each(|(dir, contexts)| -> color_eyre::Result<()> {
                let namespace = if dir.unwrap() == config.header_path {
                    "GlobalNamespace"
                } else {
                    dir.unwrap().file_name().unwrap().to_str().unwrap()
                };

                let str = contexts
                    .iter()
                    // ignore empty contexts
                    .filter(|(_, c)| !c.typedef_types.is_empty())
                    // ignore weird named types
                    .filter(|(_, c)| {
                        !c.fundamental_path
                            .file_name()
                            .unwrap()
                            .to_str()
                            .unwrap()
                            .starts_with('_')
                    })
                    // add includes
                    .map(|(_, c)| {
                        let stripped_path =
                            diff_paths(&c.fundamental_path, &config.header_path).unwrap();

                        let stripped_path_friendly = if cfg!(windows) {
                            stripped_path.to_string_lossy().replace('\\', "/")
                        } else {
                            stripped_path.to_string_lossy().to_string()
                        };
                        // replace \\ to / on Windows
                        format!("#include \"{stripped_path_friendly}\"")
                    })
                    .sorted()
                    .unique()
                    .join("\n");

                let path = dir.unwrap().join(namespace).with_extension("hpp");

                info!(
                    "Creating namespace glob include {path:?} for {} files",
                    contexts.len()
                );

                let mut file = File::create(path)?;

                writeln!(
                    file,
                    "#ifdef __cpp_modules
                    module;
                    #endif
                "
                )?;
                writeln!(file, "#pragma once")?;
                file.write_all(str.as_bytes())?;

                writeln!(file)?;
                writeln!(
                    file,
                    "#ifdef __cpp_modules
                    export module {namespace};
                    #endif
                "
                )?;

                Ok(())
            })?;
        Ok(())
    }

    pub(crate) fn cyclic_include_check(&self) -> color_eyre::Result<()> {
        info!("Checking for cyclic includes");

        fn get_headers(context: &CppContext) -> HashSet<&CppInclude> {
            let headers: HashSet<&CppInclude> = context
                .get_types()
                .values()
                .flat_map(|t| &t.requirements.required_def_includes)
                .collect();
            headers
        }

        fn check_includes(
            collection: &HashMap<CsTypeTag, CppContext>,
            typedef_path: &Path,
            context_headers: HashSet<&CppInclude>,
            visited: &HashSet<PathBuf>,
        ) -> bool {
            for header in context_headers {
                if visited.contains(&header.include) {
                    return true;
                }

                // find a context from the header
                let Some(next_context) = collection
                    .values()
                    .find(|next_context| next_context.typedef_path.ends_with(&header.include))
                else {
                    println!("No context found for include: {:?}", header.include);
                    continue;
                };

                let mut visited_copy = visited.clone();
                visited_copy.insert(header.include.clone());

                if check_includes(
                    collection,
                    &next_context.typedef_path,
                    get_headers(next_context),
                    &visited_copy,
                ) {
                    println!(
                        "Context {} includes -> {}",
                        typedef_path.display(),
                        next_context.typedef_path.display()
                    );
                    return true;
                }

                return false;
            }

            false
        }

        self.all_contexts
            .values()
            .map(|c| (&c.typedef_path, get_headers(c)))
            .try_for_each(|(path, headers)| {
                let mut visited = HashSet::new();
                visited.insert(path.clone());

                if check_includes(&self.all_contexts, path, headers, &visited) {
                    bail!("Cyclic include detected in context: {:?}", path);
                }
                Ok(())
            })?;

        Ok(())
    }
}
