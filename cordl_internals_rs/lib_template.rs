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
