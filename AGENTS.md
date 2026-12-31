# Working on cordl

cordl reads the metadata and binary of an IL2CPP Unity game and generates C++ headers, a Rust crate or JSON from it. [README.md](README.md) covers usage and the options of the generated code. This file is for changing cordl itself.

## Build and test

There are two parts:

- `cordl` is the command line program, in `src/main.rs`. It reads the IL2CPP version from the metadata and calls the libcordl for it.
- `libcordl/` generates the bindings. It's compiled once for each IL2CPP version: the packages `libcordl_v29`, `libcordl_v31` and `libcordl_v39` share `libcordl/src/`, and differ in their brocolib and `il2cpp_v*` feature. Cargo can't build one package several times with different features. Each has its own `Cargo.toml`, so make a change to the dependencies in all of them.

The `il2cpp_v*` features of `cordl` choose which versions it supports. All are on by default. Pass `--no-default-features` to build only one, which is faster.

```sh
git submodule update --init --depth 1   # test games, about 420 MB
cargo test -p cordl -p libcordl_v39 --no-default-features --features cpp,json,rust,il2cpp_v39
cargo test -p cordl -p libcordl_v31 --no-default-features --features cpp,json,rust,il2cpp_v31
cargo check --no-default-features --features cpp,json,rust,il2cpp_v29   # has no test games
```

- CI runs the v31 and v39 tests. v29 is only compiled.
- Use a separate `CARGO_TARGET_DIR` for each version to run them at the same time.
- `cargo test -p libcordl_v39 --features cpp,json,rust` runs the unit tests of libcordl. `cargo test --test fixtures json` (or `cpp`, `rust`) runs one backend on every test game.
- The Rust fixture test also compiles the generated crate, which is slow. With v39 this needs QPM2, see [cargo-build.yml](.github/workflows/cargo-build.yml).
- The C++ fixture test **doesn't compile the headers**, it only checks that they were generated. To compile them, put them in [bs-cordl](https://github.com/QuestPackageManager/bs-cordl) and build it with `-DCORDL_CHECKS`, which turns on the size and offset asserts.
- Don't run `cargo fmt` on the whole repository. Much of the code isn't formatted with it, so it would bury your change.

To generate from a game, run cordl in an empty directory. It writes to the current one: `codegen/`, `codegen-rs/`, `cordl.json` or `multi_json/`.

```sh
cordl --metadata global-metadata.dat --libil2cpp libil2cpp.so <cpp|rust|single-json|multi-json>
```

Set `RUST_LOG=warn`, because the default logs every type. Pass `--skip-clippy` with `rust`, because the Clippy pass needs a lot of memory.

Never commit game files or generated output.

## How it works

1. `libcordl/src/lib.rs` parses the files with [brocolib](https://github.com/StackDoubleFlow/brocolib) and fills the list of blacklisted types.
2. `libcordl/src/generate/metadata.rs` calculates what the metadata doesn't say directly, such as method sizes and types with duplicate names.
3. `libcordl/src/generate/cs_*.rs` and `libcordl/src/data/` build the C# model: a `TypeContextCollection` of `CsType`s, in which each type reference is a `ResolvedType`.
4. A backend turns that model into its output: `libcordl/src/generate/cpp/`, `rust/` or `json/`.

| Path | Contents |
|---|---|
| `libcordl/src/generate/offsets/` | Type sizes and field offsets, which depend on the IL2CPP version |
| `libcordl/src/generate/cs_attributes.rs` | Decodes custom attributes |
| `cordl_internals/` | C++ headers that are copied into the output |
| `cordl_internals_rs/` | The Rust equivalent, including the `cordl_type!` macro |
| `tests/fixtures.rs` | Runs each backend on the test games |

Both `cordl_internals` folders are embedded into the binary, so rebuild after changing them.

## Rules

- **Keep the C# model free of output languages.** `libcordl/src/data/` and `cs_*.rs` describe C#. Escaping, naming and leaving out what a language can't express belong in the backend. For example, the model has static properties and unescaped strings, although C++ can use neither as they are.
- **Fix shared problems once, in the model.** If every backend needs the same rule, such as skipping duplicate types, it doesn't belong in each of them.
- **The output must be the same on every run.** Don't write anything in the order of a `HashMap` or `HashSet`. Sort it first.
- **Don't store what can be derived**, and avoid fields that are only read once.
- **Keep small helpers whose name explains the code**, even if they have one caller.
- **Follow what IL2CPP does at runtime**, not what C# suggests. For example, structs have no class pointer, and generic methods have no address of their own.

## Checking a change

Generate from the same game before and after the change, and compare with `diff -r`. A refactor must not change the output. For a fix, look at every kind of difference, and say in the commit message what changes for people who use the bindings, such as renamed types.

The tests don't run anything inside a game. If a change affects runtime behaviour, such as method lookups, null checks or write barriers, say whether it was tested on a device.
