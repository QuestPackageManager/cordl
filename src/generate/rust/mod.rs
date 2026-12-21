//! The Rust backend. Every type first gets a name, so that types can refer
//! to each other. Then each one is built and printed on its own.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use color_eyre::eyre::{Result, ensure};
use itertools::Itertools;
use log::info;

use super::{
    context::TypeContext, cs_context_collection::TypeContextCollection, cs_type_tag::CsTypeTag,
    metadata::CordlMetadata, type_extensions::TypeDefinitionExtensions,
};
use model::RustType;
use names::TypeNames;

mod build;
mod dsl;
mod krate;
mod layout;
mod layout_tests;
mod model;
mod names;
mod resolver;
mod types;

const CRATE: &str = "./codegen-rs";

pub fn run_rust(
    cs_types: TypeContextCollection,
    metadata: &CordlMetadata,
    skip_clippy: bool,
) -> Result<()> {
    let root = Path::new(CRATE);
    let names = TypeNames::new(&cs_types);

    info!("Building the Rust types");
    let contexts = cs_types.get().iter().sorted_by_key(|(tag, _)| **tag);
    // Assemblies can repeat the name of a type, but Rust has one module at
    // that path. Use the first in metadata order.
    let unique_contexts = contexts
        .map(|(tag, context)| (module_path(*tag, metadata), context))
        .unique_by(|(module, _)| module.clone());
    let mut modules: krate::Modules = unique_contexts
        .map(|(module, context)| Ok((module, build_types(context, &names, metadata)?)))
        .collect::<Result<_>>()?;
    layout::complete(&mut modules, metadata.is_msvc);

    info!("Writing the crate");
    krate::write(root, &modules)?;
    layout_tests::write(&root.join("layout-tests"), &modules, &names, metadata)?;
    // Free the memory for clippy, which needs a lot of it.
    drop((modules, cs_types));

    if !skip_clippy
        && let Err(e) = cargo(root, &["clippy", "-j1", "--all-targets", "--all-features", "--fix",
            "--allow-dirty", "--allow-staged", "--allow-no-vcs"])
    {
        eprintln!("Clippy failed: {e}");
    }
    println!("Formatting files...");
    cargo(root, &["fmt"])
}

fn module_path(tag: CsTypeTag, metadata: &CordlMetadata) -> PathBuf {
    let definition = &metadata.metadata.global_metadata.type_definitions[tag.get_tdi()];
    names::module_path(&definition.get_name_components(metadata.metadata))
}

/// The types of one module, sorted by name.
fn build_types(
    context: &TypeContext,
    names: &TypeNames,
    metadata: &CordlMetadata,
) -> Result<Vec<RustType>> {
    let visible = context.typedef_types.values().filter(|cs| !cs.is_compiler_generated);
    let mut types: Vec<_> = visible
        .sorted_by_key(|cs| cs.self_tag)
        .map(|cs| build::build(cs, names, metadata))
        .try_collect()?;
    types.sort_by(|a, b| a.name.ident().cmp(b.name.ident()));
    Ok(types)
}

/// Runs cargo with the toolchain of the generated crate.
fn cargo(root: &Path, args: &[&str]) -> Result<()> {
    let status =
        Command::new("cargo").env_remove("RUSTUP_TOOLCHAIN").args(args).current_dir(root).status()?;
    ensure!(status.success(), "cargo {} failed: {status}", args[0]);
    Ok(())
}
