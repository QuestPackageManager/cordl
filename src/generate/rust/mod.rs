//! The Rust backend. Every type first gets a name, so that types can refer
//! to each other. Then each one is built and printed on its own.

use std::{path::Path, process::Command};

use color_eyre::eyre::{Result, ensure};
use itertools::Itertools;
use log::info;

use super::{
    cs_context_collection::TypeContextCollection, metadata::CordlMetadata,
    type_extensions::TypeDefinitionExtensions,
};

mod build;
mod dsl;
mod krate;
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
    let names = names::TypeNames::new(&cs_types);

    info!("Building the Rust types");
    let modules: krate::Modules = cs_types
        .get()
        .iter()
        .sorted_by_key(|(tag, _)| **tag)
        .map(|(tag, context)| {
            let definition = &metadata.metadata.global_metadata.type_definitions[tag.get_tdi()];
            let name = definition.get_name_components(metadata.metadata);
            (names::module_path(&name), context)
        })
        // Assemblies can repeat the name of a type, but Rust has one module
        // at that path. Use the first in metadata order.
        .unique_by(|(module, _)| module.clone())
        // Build the Rust types for each module.
        .map(|(module, context)| {
            let mut types: Vec<_> = context
                .typedef_types
                .values()
                .filter(|cs| !cs.is_compiler_generated)
                .sorted_by_key(|cs| cs.self_tag)
                .map(|cs| build::build(cs, &names, metadata))
                .try_collect()?;
            types.sort_by(|a, b| a.name.ident().cmp(b.name.ident()));
            Ok((module, types))
        })
        .collect::<Result<_>>()?;
    build::warn_open_parents(modules.values().flatten());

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

/// Runs cargo with the toolchain of the generated crate.
fn cargo(root: &Path, args: &[&str]) -> Result<()> {
    let status =
        Command::new("cargo").env_remove("RUSTUP_TOOLCHAIN").args(args).current_dir(root).status()?;
    ensure!(status.success(), "cargo {} failed: {status}", args[0]);
    Ok(())
}
