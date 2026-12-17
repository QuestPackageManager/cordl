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

The generated code caches generic lookups by concrete type. When adding a direct dependency on quest-hook-rs, keep its default features off and match the generated manifest. Cargo merges dependency features, and the optional upstream method cache can conflate closed generic classes with the same name and method signature.
