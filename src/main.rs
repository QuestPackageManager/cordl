//! Reads the IL2CPP version of a `global-metadata.dat`, and generates bindings
//! with the libcordl for that version. The ones whose feature is on are linked
//! into this binary.

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use clap::Parser;
use color_eyre::eyre::{Context, Result, bail, ensure};
use log::info;

/// What every `global-metadata.dat` starts with. The version follows it.
const SANITY: u32 = 0xFAB11BAF;

/// The IL2CPP versions this was built for.
const IL2CPP_VERSIONS: &[u32] = &[
    #[cfg(feature = "il2cpp_v29")]
    29,
    #[cfg(feature = "il2cpp_v31")]
    31,
    #[cfg(feature = "il2cpp_v39")]
    39,
];

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum TargetLang {
    #[cfg(feature = "cpp")]
    Cpp,
    #[cfg(feature = "json")]
    SingleJSON,
    #[cfg(feature = "json")]
    MultiJSON,
    #[cfg(feature = "rust")]
    Rust,
}

#[derive(Parser)]
#[clap(author, version, about, long_about = None)]
struct Cli {
    /// The global-metadata.dat file to use
    /// Path:
    /// - Windows: <game folder>/il2cpp_data/Metadata/global-metadata.dat
    /// - Linux: <game folder>/il2cpp_data/Metadata/global-metadata.dat
    /// - Android: <apk>/assets/bin/Data/Metadata/global-metadata.dat
    /// - iOS: <game folder>/il2cpp_data/Metadata/global-metadata.dat
    #[clap(short, long, value_parser, value_name = "FILE")]
    metadata: PathBuf,

    /// The il2cpp file to use
    /// For Windows, this is GameAssembly.dll
    /// For Linux and Android, this is libil2cpp.so
    /// For iOS, this is libil2cpp.a
    /// Path:
    /// - Windows: <game folder>/GameAssembly.dll
    /// - Linux/Android: <game folder>/libil2cpp.so
    /// - iOS: <game folder>/libil2cpp.a
    #[clap(short, long, value_parser, value_name = "FILE")]
    libil2cpp: PathBuf,

    /// Whether to format
    #[clap(short, long)]
    format: bool,

    /// Skip the generated Rust crate's all-features Clippy pass.
    #[cfg(feature = "rust")]
    #[clap(long)]
    skip_clippy: bool,

    #[clap(short, long)]
    remove_verbose_comments: bool,

    /// Make the setters of C++ fields use the garbage collector's write barriers
    #[cfg(feature = "cpp")]
    #[clap(long)]
    write_barriers: bool,

    #[clap(value_parser)]
    target: TargetLang,

    /// Whether to generate generic method specializations
    #[clap(short, long)]
    gen_generic_methods_specializations: bool,
}

/// Runs one version's libcordl. This is a macro because each has its own types.
macro_rules! generate {
    ($libcordl:ident, $cli:expr) => {{
        let cli = $cli;
        $libcordl::generate($libcordl::Options {
            metadata: cli.metadata,
            libil2cpp: cli.libil2cpp,
            format: cli.format,
            #[cfg(feature = "rust")]
            skip_clippy: cli.skip_clippy,
            remove_verbose_comments: cli.remove_verbose_comments,
            #[cfg(feature = "cpp")]
            write_barriers: cli.write_barriers,
            target: match cli.target {
                #[cfg(feature = "cpp")]
                TargetLang::Cpp => $libcordl::TargetLang::Cpp,
                #[cfg(feature = "json")]
                TargetLang::SingleJSON => $libcordl::TargetLang::SingleJSON,
                #[cfg(feature = "json")]
                TargetLang::MultiJSON => $libcordl::TargetLang::MultiJSON,
                #[cfg(feature = "rust")]
                TargetLang::Rust => $libcordl::TargetLang::Rust,
            },
            gen_generic_methods_specializations: cli.gen_generic_methods_specializations,
        })
    }};
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let cli = Cli::parse();
    pretty_env_logger::formatted_builder()
        .filter_level(log::LevelFilter::Trace)
        .parse_default_env()
        .init();
    if !cli.format {
        info!("Add --format/-f to format with clang-format at end")
    }

    println!("Running on {}", Path::new("./").canonicalize()?.display());

    let version = File::open(&cli.metadata)
        .map_err(Into::into)
        .and_then(read_il2cpp_version)
        .with_context(|| {
            format!("Unable to read the IL2CPP version of {}", cli.metadata.display())
        })?;

    match version {
        #[cfg(feature = "il2cpp_v29")]
        29 => generate!(libcordl_v29, cli),
        #[cfg(feature = "il2cpp_v31")]
        31 => generate!(libcordl_v31, cli),
        #[cfg(feature = "il2cpp_v39")]
        39 => generate!(libcordl_v39, cli),
        _ => bail!(
            "{} is for IL2CPP v{version}, but this cordl was built for {IL2CPP_VERSIONS:?}",
            cli.metadata.display()
        ),
    }
}

fn read_il2cpp_version(mut metadata: impl Read) -> Result<u32> {
    let mut read_u32 = || -> Result<u32> {
        let mut bytes = [0; 4];
        metadata.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    };
    ensure!(read_u32()? == SANITY, "This isn't IL2CPP metadata, or it's encrypted");
    read_u32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version() {
        let header = [0xAF, 0x1B, 0xB1, 0xFA, 39, 0, 0, 0, 0x7C, 1];
        assert_eq!(read_il2cpp_version(&header[..]).unwrap(), 39);
        assert!(read_il2cpp_version(&header[..6]).is_err());
        assert!(read_il2cpp_version(&[0; 8][..]).is_err());
    }
}
