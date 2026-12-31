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
cargo run --release -- --metadata ./global-metadata.dat --libil2cpp ./libil2cpp.so cpp
```

cordl reads the IL2CPP version from the metadata, and supports v29, v31 and v39. To build it faster for a single version, use its feature: `--no-default-features --features cpp,json,rust,il2cpp_v39`.

Change `cpp` to the target generation of your choosing. Use the `single-json` or `multi-json` target if you wish to use it for other means.

### Tests
The tests run cordl on small Unity projects built for Android, Linux and Windows. They are in submodules, about 420 MB in total:

```sh
git submodule update --init --depth 1
cargo test
cargo test --no-default-features --features cpp,json,rust,il2cpp_v31
```

To add a Unity version, add it to `UNITY_VERSIONS` in `tests/common/mod.rs`.

### C++ headers

Define `CORDL_CHECKS` when compiling to enable the static asserts that check type sizes and field offsets. They are off by default.

Calling an instance method on a null pointer throws a `NullException`, unless `NO_RUNTIME_INSTANCE_METHOD_NULL_CHECKS` is defined. Compile with `-fno-delete-null-pointer-checks` to rely on that: C++ assumes that `this` is never null, so clang removes these checks from optimized builds otherwise.

Pass `--write-barriers` to cordl to make the field setters tell the garbage collector about the references they write, which an incremental collector needs. It's off by default. It only covers assigning to a field (`object->field = value`): writing through a reference to the field, such as `object->field.x = value`, doesn't use a barrier, and neither do the setters of structs.

### Rust bindings

For a v39 game, generate and check the crate from the repository root with matching metadata and library files.

```sh
cargo run --release --no-default-features --features rust,il2cpp_v39 -- --metadata ./global-metadata.dat --libil2cpp ./libil2cpp.so --skip-clippy rust
cd codegen-rs
cargo test --lib
cargo clippy --lib --features 'System+Collections+Generic+List_1'
```

Generation replaces `codegen-rs/src`, `Cargo.toml` and `rust-toolchain.toml`. The generated crate selects the IL2CPP version of the game and pins the nightly used by quest-hook-rs. The example skips the automatic all-features Clippy pass, which can require significant memory for large games. Check the features your mod uses from inside the generated crate.

Only the files of the enabled types are compiled. Each namespace module and each type's file has a `ns_` feature, such as `ns_UnityEngine+UI` or `ns_HMUI+AnimatedSwitchView`, which gates its `mod` line. A type's feature turns on the `ns_` feature of its file, which turns on its namespace's. Each type is one `cordl_type!` call, which lists its fields, methods and other facts and expands to the struct, its trait impls and its methods. The macro is documented in `src/__cordl/dsl.rs`. cordl copies `src/__cordl/` from `cordl_internals_rs/glue/`. Debug builds use helpers tuned for compile time and release builds use ones that inline the cached fast path. The `release_glue` feature makes debug builds use the release helpers.

The optional `traits` feature gives every interface and abstract class a trait of its overridable methods, named `<Type>_Methods`: the abstract ones are required of whoever implements it, and an ordinary virtual has a default body. The bindings never implement these traits; they are the contract for implementing the C# type elsewhere, such as in [merge-rs](https://github.com/Fernthedev/Merge), where a missing override is a compile error.

The optional `enum_names` feature gives enums `values()`, which iterates over every value, `name()`, `from_name()` and `from_value()`. It also implements `Display` and `FromStr`. The names are the C# ones. Enums nested in generic types, and ones without constants, don't get these.

The fields of a struct with an explicit layout can overlap, so they are functions: `color.r()` and `color.set_r(255)`. The getter is `unsafe` if the bytes may not be a valid value of the field's type.

A constant of an enum type is a number if no variant has its value, such as a combination of flags.

Classes that inherit from `UnityEngine.Object` implement `libil2cpp::UnityObject`. Using a destroyed one through a `Gc` throws a `NullReferenceException`; `GcTracked::is_awake` checks for that first.

A C# `char` is a `libil2cpp::Il2CppChar`. A method that returns a `ref T` gives a copy of the `T`, because il2cpp follows the reference.

cordl also writes `codegen-rs/layout-tests/`, a crate that compares sizes and field offsets with the ones in the game binary. Run `cargo test` in it, which works on the host. It checks the types listed in `cordl_internals_rs/layout_types.txt`.

The backend is in `libcordl/src/generate/rust/`. It names every type (`names.rs`), builds each one as plain data (`build.rs`), prints it (`dsl.rs`) and writes the crate (`krate.rs`).

Generated bindings require a version of quest-hook-rs that exports `libil2cpp::GenericCache` and `libil2cpp::RankedArray`. If your mod also depends on quest-hook-rs, use the same Git source and IL2CPP version as the generated crate. The bindings depend only on its `libil2cpp` crate, with no feature but the IL2CPP version, so a mod chooses the hook backend and the other features of `quest_hook` itself.
