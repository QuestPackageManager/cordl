//! Tells the source where `cordl_internals/` is. The package of each version is in
//! its own directory, so it can't use a path relative to that.

use std::{env, path::Path};

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let internals = Path::new(&manifest_dir)
        .ancestors()
        .map(|directory| directory.join("cordl_internals"))
        .find(|internals| internals.is_dir())
        .expect("cordl_internals/ is missing");
    println!("cargo:rustc-env=CORDL_INTERNALS_DIR={}", internals.display());
    println!("cargo:rerun-if-changed={}", internals.display());
}
