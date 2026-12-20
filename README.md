# cordl

Cordl (pardon the odd name) is a tool that parses global metadata, runtime registration and code registration information from a Unity game generated using IL2CPP.

It allows static analysis of various informations provided by IL2CPP such as class info, methods and others. Cordl offers the following generation outputs:

- C++ header only
- Rust crate
- JSON

This is a frontend for [brocolib](https://github.com/StackDoubleFlow/brocolib).

As it stands, brocolib only supports ARM instructions and is intended for Android use. This may be expanded further on.

## Usage

Requires Ubuntu 22.04 (lib6 requirement)

While this may generate headers for Android IL2CPP (or any future supported platforms), you are highly suggested to run this under WSL for convenience.

`libclang` is required for building the binary.

## Running

Find the `global-metadata.dat` and `libil2cpp.so` in your IL2CPP binary and run:

```sh
cargo run --features il2cpp_v39 -- --metadata ./global-metadata.dat --libil2cpp ./libil2cpp.so cpp
```

Change `cpp` to the target generation of your choosing. Use the `json` target if you wish to use it for other means.

### Rust bindings

For a v39 game, generate and check the crate from the repository root with matching metadata and library files.

```sh
cargo run --release --no-default-features --features rust,il2cpp_v39 -- --metadata ./global-metadata.dat --libil2cpp ./libil2cpp.so --skip-clippy rust
cd codegen-rs
cargo test --lib
cargo clippy --lib --features 'System+Collections+Generic+List_1'
```

Generation replaces `codegen-rs/src`, `Cargo.toml` and `rust-toolchain.toml`. The generated crate selects the same IL2CPP version as cordl and pins the nightly used by quest-hook-rs. The example skips the automatic all-features Clippy pass, which can require significant memory for large games. Check the features your mod uses from inside the generated crate.

Each type has a feature named after its full name, such as `UnityEngine+UI+Graphic`. Each namespace also has a feature, such as `UnityEngine+UI`, which turns on every type in that namespace and the types nested in them. A namespace inside it, such as `UnityEngine+UI+Collections`, has its own feature. Types without a namespace are in `GlobalNamespace`. If a type feature already has the name of a namespace, the namespace feature starts with `cordl_namespace_`.

Generated bindings require a version of quest-hook-rs that exports `libil2cpp::GenericCache` and `libil2cpp::RankedArray`. If your mod also depends on quest-hook-rs, use the same Git source and IL2CPP version as the generated crate.
