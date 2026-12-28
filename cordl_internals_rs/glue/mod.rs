//! Helpers shared by every generated binding. cordl writes this directory
//! into the crate as `src/__cordl/`; edit `cordl_internals_rs/glue/` in
//! cordl instead.
//!
//! Each generated type is one `cordl_type!` call, from `dsl.rs`, instead of
//! spelling out each lookup and trait impl. That keeps the source small,
//! which is what rust-analyzer's memory use and rustc's parse time grow with.
//!
//! The macros are `macro_rules!`, not proc macros, so rust-analyzer expands
//! them even with proc macros turned off.
//!
//! The functions the macros call come in two builds with the same API:
//!
//! - `dev.rs`, for debug builds: no inline hints, so each function is
//!   compiled once and shared, not copied into every codegen unit that
//!   calls it.
//! - `release.rs`, for release builds: the cached fast path is inlined
//!   into each generated method, and the first lookup is kept out of line.
//!
//! Release builds use `release.rs`. The `release_glue` feature makes debug
//! builds use it too, such as to profile one.

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt::Debug;
use std::sync::{LazyLock, OnceLock, RwLock};

use libil2cpp::{Generics, Il2CppClass, MethodInfo, Type};

#[macro_use]
mod dsl;

// Pick the dev or release build of the functions; both have the same API.
#[cfg(not(any(feature = "release_glue", not(debug_assertions))))]
mod dev;
#[cfg(not(any(feature = "release_glue", not(debug_assertions))))]
pub use dev::*;

#[cfg(any(feature = "release_glue", not(debug_assertions)))]
mod release;
#[cfg(any(feature = "release_glue", not(debug_assertions)))]
pub use release::*;

/// Glob-imported by every generated file. Items a file defines itself take
/// priority over a glob import, so a C# type with the same name still wins.
pub mod prelude {
    pub use super::CordlArg;
    pub use libil2cpp as __il;
}

/// The bounds a generic argument needs to be passed to or returned from
/// IL2CPP: `Type + Argument + Returned`.
pub trait CordlArg:
    Type + libil2cpp::Argument + libil2cpp::Returned
{
}
impl<T: Type + libil2cpp::Argument + libil2cpp::Returned> CordlArg for T {}

/// `N` bytes of a struct that have no field, aligned like `A`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Padding<const N: usize, A> {
    align: [A; 0],
    pub bytes: [u8; N],
}
impl<const N: usize, A> Default for Padding<N, A> {
    fn default() -> Self {
        Self { align: [], bytes: [0; N] }
    }
}
impl<const N: usize, A> Debug for Padding<N, A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Padding<{N}>")
    }
}

/// No constant of an enum has this name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownEnumName {
    pub enum_name: &'static str,
    pub name: String,
}
impl std::fmt::Display for UnknownEnumName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} has no constant {:?}", self.enum_name, self.name)
    }
}
impl std::error::Error for UnknownEnumName {}

/// Finds a method the first time it is called: `(is_static, name)`.
///
/// A plain function pointer rather than a closure, so that the caches below
/// are not generic. A closure would compile `OnceLock::get_or_init` again
/// for every generated method.
pub type FindMethod = fn(bool, &'static str) -> &'static MethodInfo;

/// Where a method stays cached after its first lookup.
pub trait MethodCache: Sync {
    /// `key` tells generic instantiations apart. [`M`] ignores it.
    fn lookup(
        &'static self,
        key: TypeId,
        find: FindMethod,
        is_static: bool,
        name: &'static str,
    ) -> &'static MethodInfo;
}

/// Cache for a method whose lookup is the same every call: neither its
/// declaring type nor the method itself is generic.
///
/// Each generated method declares one as a `static`. Starts empty, and holds
/// the `MethodInfo` after the first call.
pub struct M(OnceLock<&'static MethodInfo>);

impl M {
    /// `const`, so it can initialize a `static`.
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }
}

/// "Generic M": cache for a method of a generic type, or a generic method.
/// A `static` in a generic function is shared by every instantiation, so
/// this keys each one by the `TypeId` of `(Self, G)`.
pub struct GM(TypeMap<MethodInfo>);

impl GM {
    /// `const`, so it can initialize a `static`. Allocates on first use.
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(TypeMap::new())
    }
}

// `M`'s impl is in dev.rs/release.rs, which inline it differently.
impl MethodCache for GM {
    fn lookup(
        &'static self,
        key: TypeId,
        find: FindMethod,
        is_static: bool,
        name: &'static str,
    ) -> &'static MethodInfo {
        self.0.get(key, || find(is_static, name))
    }
}

/// Values found once for each closed type, keyed by its `TypeId`. Not
/// generic, so it is compiled once.
pub struct TypeMap<T: 'static>(LazyLock<RwLock<HashMap<TypeId, &'static T>>>);

impl<T: 'static> TypeMap<T> {
    /// `const`, so it can initialize a `static`. The map is made on first use.
    pub const fn new() -> Self {
        Self(LazyLock::new(RwLock::default))
    }

    /// Returns the value stored for `key`, calling `init` to find it the
    /// first time. Readers share the lock; only a miss takes it to write.
    fn get(&self, key: TypeId, init: impl FnOnce() -> &'static T) -> &'static T {
        if let Some(value) = self.0.read().unwrap().get(&key) {
            return value;
        }
        // Resolving a class or method can itself need another
        // instantiation, so don't hold the lock while doing it. If two
        // threads race, the first value stored wins.
        let value = init();
        *self.0.write().unwrap().entry(key).or_insert(value)
    }
}

/// Cache for `Type::class` of a class that is not generic. Each `Type`
/// impl declares one as a `static`, like [`M`] for methods.
pub type ClassCache = OnceLock<&'static Il2CppClass>;

/// `Type::class` of a class that is not generic.
pub fn class(cache: &'static ClassCache, namespace: &'static str, name: &'static str) -> &'static Il2CppClass {
    cache.get_or_init(|| find_class(namespace, name))
}

/// Cache for `Type::class` of a generic class, per instantiation, like
/// [`GM`] for methods. Keyed by the `TypeId` of the closed type.
pub type GenericClassCache = TypeMap<Il2CppClass>;

/// `Type::class` of the generic class `T`, instantiated with `G`.
pub fn generic_class<T: 'static, G: Generics + 'static>(
    cache: &'static GenericClassCache,
    namespace: &'static str,
    name: &'static str,
) -> &'static Il2CppClass {
    generic_class_by_id(cache, TypeId::of::<T>(), find_generic_class::<G>, namespace, name)
}

// The non-generic half of `generic_class`, so that it compiles once.
fn generic_class_by_id(
    cache: &'static GenericClassCache,
    key: TypeId,
    find: fn(&str, &str) -> &'static Il2CppClass,
    namespace: &'static str,
    name: &'static str,
) -> &'static Il2CppClass {
    cache.get(key, || find(namespace, name))
}

/// Looks up a class by namespace and name.
#[inline(never)]
pub fn find_class(namespace: &str, name: &str) -> &'static Il2CppClass {
    Il2CppClass::find(namespace, name).unwrap_or_else(|| no_class(namespace, name))
}

/// [`find_class`] for a generic class, instantiated with `G`.
#[inline(never)]
pub fn find_generic_class<G: Generics + 'static>(
    namespace: &str,
    name: &str,
) -> &'static Il2CppClass {
    match find_class(namespace, name).make_generic::<G>() {
        Ok(Some(class)) => class,
        Ok(None) => no_generic_class(namespace, name),
        Err(e) => generic_class_failed(namespace, name, &e),
    }
}

// The panics live in these functions, out of line, so that formatting them
// is compiled once instead of in every generated method.

#[cold]
#[inline(never)]
pub(crate) fn no_method(class: &Il2CppClass, name: &str, n: usize, e: &dyn Debug) -> ! {
    panic!("no matching methods found for non-void {class}.{name}({n}) Cause: {e:?}")
}

#[cold]
#[inline(never)]
pub(crate) fn no_constructor(class: &Il2CppClass, e: &dyn Debug) -> ! {
    panic!("no matching constructor found for {class}(...) Cause: {e:?}")
}

#[cold]
#[inline(never)]
pub(crate) fn no_slot(slot: u16, name: &str) -> ! {
    panic!("no vtable method found for slot {slot} of {name}")
}

#[cold]
#[inline(never)]
pub(crate) fn no_generic_method(name: &str) -> ! {
    panic!("generic method instantiation returned no method for {name}")
}

#[cold]
#[inline(never)]
pub(crate) fn generic_method_failed(name: &str, e: &dyn Debug) -> ! {
    panic!("failed to instantiate generic method {name}: {e:?}")
}

#[cold]
#[inline(never)]
fn no_class(namespace: &str, name: &str) -> ! {
    panic!("Class {namespace}.{name} not found")
}

#[cold]
#[inline(never)]
fn no_generic_class(namespace: &str, name: &str) -> ! {
    panic!("generic class instantiation returned no class for {namespace}.{name}")
}

#[cold]
#[inline(never)]
fn generic_class_failed(namespace: &str, name: &str, e: &dyn Debug) -> ! {
    panic!("failed to instantiate generic class {namespace}.{name}: {e:?}")
}
