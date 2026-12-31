use std::{path::Path, process::Command};

use color_eyre::{Section, eyre::Result};
use filesize::PathExt;
use itertools::Itertools;
use log::{error, info, warn};
use rayon::iter::{ParallelBridge, ParallelIterator};
use walkdir::DirEntry;

use crate::{
    INTERNALS_DIR,
    generate::{
        cpp::{
            config::CppGenerationConfig,
            cpp_context_collection::CppContextCollection,
            handlers::{object, unity, value_type},
        },
        cs_context_collection::TypeContextCollection,
        metadata::CordlMetadata,
    },
};

pub fn run_cpp(
    cs_collection: TypeContextCollection,
    metadata: &CordlMetadata,
    config: &CppGenerationConfig,
    format: bool,
) -> color_eyre::Result<()> {
    let mut cpp_context_collection =
        CppContextCollection::from_cs_collection(cs_collection, metadata, config);

    info!("Registering handlers!");
    unity::register_unity(metadata, &mut cpp_context_collection)?;
    object::register_system(metadata, &mut cpp_context_collection)?;
    value_type::register_value_type(metadata, &mut cpp_context_collection)?;

    if config.header_path.exists() {
        std::fs::remove_dir_all(&config.header_path)?;
    }
    std::fs::create_dir_all(&config.header_path)?;

    info!(
        "Copying config to codegen folder {:?}",
        config.dst_internals_path
    );

    std::fs::create_dir_all(&config.dst_internals_path)?;

    // extract contents of the cordl internals folder into destination
    INTERNALS_DIR.extract(&config.dst_internals_path)?;

    info!("Writing all");
    cpp_context_collection.write_all(config)?;
    cpp_context_collection.write_namespace_headers(config)?;

    if format {
        format_files(&config.header_path)?;
    }

    Ok(())
}

fn format_files(header_path: &Path) -> color_eyre::Result<()> {
    info!("Formatting!");

    use walkdir::WalkDir;

    let files: Vec<DirEntry> = WalkDir::new(header_path)
        .into_iter()
        .filter(|f| f.as_ref().is_ok_and(|f| f.path().is_file()))
        .try_collect()?;

    let file_count = files.len();

    info!(
        "{file_count} files across {} threads",
        rayon::current_num_threads()
    );
    // easily get file size for a given file
    fn file_size(file: &DirEntry) -> usize {
        match std::fs::metadata(file.path()) {
            Ok(data) => file.path().size_on_disk_fast(&data).unwrap() as usize,
            Err(_) => 0,
        }
    }

    // TODO: Debug
    warn!("Do not run with debugger, for some reason an early abrupt exit.");

    files
        .iter()
        // sort on file size
        .sorted_by(|a, b| file_size(a).cmp(&file_size(b)))
        // reverse to go big -> small, so we can work on other files while big files are happening
        .rev()
        // parallelism
        .enumerate()
        .par_bridge()
        .try_for_each(|(file_num, file)| -> Result<()> {
            let path = file.path();
            info!(
                "Formatting [{}/{file_count}] {}",
                file_num + 1,
                path.display()
            );
            let mut command = Command::new("clang-format");
            command.arg("-i").arg(path);

            let spawn = command
                .output()
                .suggestion("You may be missing clang-format. Ensure it is on PATH")?;

            if !spawn.stderr.is_empty() {
                error!(
                    "Error {} {}",
                    path.display(),
                    String::from_utf8(spawn.stderr)?
                );
            }

            spawn.status.exit_ok()?;

            Ok(())
        })?;

    info!("Done formatting!");
    Ok(())
}
