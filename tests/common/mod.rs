//! The Unity projects that the tests run on: the fixtures of brocolib, in the
//! submodules in `tests/binaries/`. There are none for `il2cpp_v29`.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Every Unity version there is a project for, in `tests/binaries/`.
pub const UNITY_VERSIONS: &[&str] = &[
    #[cfg(feature = "il2cpp_v31")]
    "il2cpp_v31/unity-2022.3.33f1",
    #[cfg(feature = "il2cpp_v31")]
    "il2cpp_v31/unity-6000.0.65f1",
    #[cfg(feature = "il2cpp_v39")]
    "il2cpp_v39/unity-6000.3.21f1",
];

/// The systems each project is built for, and the name of its library there.
pub const PLATFORMS: [(&str, &str); 3] = [
    ("android", "libil2cpp.so"),
    ("linux", "GameAssembly.so"),
    ("windows", "GameAssembly.dll"),
];

pub struct Fixture {
    /// Such as `il2cpp_v39/unity-6000.3.21f1/linux`.
    pub name: String,
    pub metadata: PathBuf,
    pub library: PathBuf,
}

/// Every Unity version on every platform.
pub fn fixtures() -> impl Iterator<Item = Fixture> {
    // libcordl's packages use this too, from their own directories.
    let binaries = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|directory| directory.join("tests/binaries"))
        .find(|binaries| binaries.is_dir())
        .expect("tests/binaries is missing");
    let projects = UNITY_VERSIONS
        .iter()
        .flat_map(|version| PLATFORMS.map(|(os, library)| (format!("{version}/{os}"), library)));
    projects.map(move |(name, library)| {
        let directory = binaries.join(&name);
        let library = directory.join(library);
        assert!(
            fs::exists(&library).unwrap(),
            "{} is missing. Run `git submodule update --init`",
            library.display()
        );
        Fixture { name, metadata: directory.join("global-metadata.dat"), library }
    })
}
