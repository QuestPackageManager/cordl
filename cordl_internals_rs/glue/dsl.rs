//! `cordl_type!`, the one macro every generated file calls, and the macros
//! it expands to. It takes the facts about a C# type and writes the struct,
//! its trait impls, constants, nested types and methods:
//!
//! ```ignore
//! cordl_type! {
//!     #[il2cpp("HMUI", "Foo`1", feature = "HMUI+Foo_1")]
//!     class Foo_1<T>: crate::HMUI::Bar {
//!         implements { crate::System::IDisposable }
//!         fields { pub _count: i32, pub _value: T }
//!         consts { MAX: i32 = 3i32; }
//!         types { #[cfg(feature = "HMUI+Foo_1+Baz")] pub Baz = crate::HMUI::Foo_1_Baz<T>; }
//!         methods {
//!             ctor fn New(count: i32);
//!             inst fn get_Count() -> i32;
//!             static fn Create<U>(value: U) -> __il::Gc<crate::HMUI::Foo_1<T>>;
//!             virtual(4) fn Dispose();
//!             inst fn _ctor(count: i32) = ".ctor";
//!         }
//!     }
//! }
//! ```
//!
//! - The kinds are `class`, `interface` (no parent), `struct` (no parent) and
//!   `enum Foo: i32 { A = 0i32, B = 1i32 }`.
//!   An enum constant can end in `=> "name"`, its C# name if that is different.
//!   After a `;` come other names for a variant, such as `C = B`. With the
//!   crate's `enum_names` feature, an enum has `name`, `from_name`,
//!   `from_value`, `values`, `Display` and `FromStr`.
//! - `class Foo: Bar, contract = Foo_Methods { .. }` is one C# forbids
//!   constructing. After the parent, `fields_at` and `parent_fields` and then
//!   `contract`. An interface always has its own `contract = Foo_Methods`.
//!   That is a trait of the type's overridable methods, under the crate's
//!   `traits` feature: an abstract method (or any of an interface's) is
//!   required of whoever implements it, and an ordinary virtual has a
//!   default body. See [`cordl_contract!`].
//! - `class Foo: Bar, marker = UnityObject { .. }` is `UnityEngine.Object` or a
//!   class that inherits from it. It implements libil2cpp's trait of that name,
//!   so that using a destroyed one through a `Gc` throws. It comes last.
//! - `il2cpp` gives the namespace and name to look the class up by. `feature`
//!   compiles the constants, nested types, methods and interfaces; the rest
//!   needs only the `#[cfg]` on the call itself.
//! - `class Foo: Bar, fields_at = 0x61 { .. }` is a class whose fields start in
//!   the padding at the end of `Bar`.
//! - `class Foo<T>: Bar<T>, parent_fields = 0x18 { a: T, } { .. }` is a class whose
//!   parent stores a `T`, so where its own fields start depends on `T`. This
//!   repeats the fields of the parents from 0x18 on.
//! - `struct Foo, packed = 4 { .. }` is a struct with `Pack = 4`.
//! - `struct Foo, default = zeroed { .. }` is a struct that always has a
//!   `Default`. It has padding, so it can't be written as a literal.
//! - `accessors { safe fn r, set_r: u8 = 0x0; }`, after `fields`, is for the
//!   fields of a struct with an explicit layout, which can overlap. `r()`
//!   copies the field at that offset, and `set_r(value)` writes it. The getter is
//!   `unsafe` if another field, or a struct of all zeros, can give it a value
//!   that its type doesn't allow, such as a `bool` of 2.
//! - Sections come in the order above. Leave out the empty ones.
//! - `inst` and `virtual` methods take `&mut self`. The number is the vtable
//!   slot: each call looks up the override the object's class has there.
//! - `abstract` methods take the slot too, and are called like `virtual`
//!   ones. They are the required methods of the type's contract trait.
//! - A method returns `Result` of the type given, or of `Void`. `ctor`
//!   allocates the object and returns `Result<Gc<Self>>`.
//! - `-> T as __il::ByRefMut<T>` is a C# `ref T`. Calling the method gives a
//!   copy of the value, because il2cpp follows the `ref`. The contract trait
//!   returns the `ref` itself.
//! - `= "name"` is the C# name, when the Rust name is different.
//!
//! All members have the same shape, so that plain repetitions match them. Do
//! not recurse over them: some classes have thousands of methods.

/// Defines a C# type. See the module docs.
///
/// Each arm rewrites its header for [`cordl_define!`]:
/// `kind [generics] Name, namespace, C# name, feature, [parent] { sections }`.
macro_rules! cordl_type {
    (
        #[il2cpp($ns:literal, $cs:literal, feature = $feature:literal)]
        class $name:ident $(<$($g:ident),+>)? : $parent:ty
        $(, fields_at = $fields_at:literal)?
        $(, parent_fields = $start:literal { $($parent_fields:tt)* })?
        $(, contract = $contract:ident)?
        $(, marker = $marker:ident)? {
            $($body:tt)*
        }
    ) => {
        cordl_marker! { [$($marker)?] [$($($g),+)?] $name }
        cordl_define! {
            class [$($($g),+)?] $name, $ns, $cs, $feature,
            [$parent $(, $fields_at)? $(, $start { $($parent_fields)* })?]
            [$($contract)?] { $($body)* }
        }
    };
    (
        #[il2cpp($ns:literal, $cs:literal, feature = $feature:literal)]
        interface $name:ident $(<$($g:ident),+>)?, contract = $contract:ident { $($body:tt)* }
    ) => {
        cordl_define! {
            interface [$($($g),+)?] $name, $ns, $cs, $feature,
            [::libil2cpp::Il2CppObject] [$contract] { $($body)* }
        }
    };
    (
        #[il2cpp($ns:literal, $cs:literal, feature = $feature:literal)]
        struct $name:ident $(<$($g:ident),+>)? 
        $(, packed = $packed:literal)? $(, default = $default:ident)? { $($body:tt)* }
    ) => {
        cordl_define! {
            struct [$($($g),+)?] $name, $ns, $cs, $feature,
            [$(packed = $packed)? $(default = $default)?] [] { $($body)* }
        }
    };
    (
        #[il2cpp($ns:literal, $cs:literal)]
        enum $name:ident $(<$($g:ident),+>)? : $repr:ident { $($variants:tt)* }
    ) => {
        cordl_enum! { [$($($g),+)?] $name: $repr { $($variants)* } }
        cordl_value_type!([$($($g),+)?] $name<$($($g),+)?>, $ns, $cs);
    };
}

/// A trait of libil2cpp that says something about the class, if it has one.
macro_rules! cordl_marker {
    ([] $($rest:tt)*) => {};
    ([$marker:ident] [$($g:ident),*] $name:ident) => {
        // SAFETY: cordl reads what the class inherits from in the metadata.
        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::$marker for $name<$($g),*> {}
    };
}

/// Everything but the header of a class, interface or struct.
macro_rules! cordl_define {
    (
        $kind:ident $generics:tt $name:ident, $ns:literal, $cs:literal, $feature:literal,
        $parent:tt $contract:tt {
            $(implements { $($iface:ty),* $(,)? })?
            $(fields { $($fields:tt)* })?
            $(accessors { $($accessors:tt)* })?
            $(consts { $($consts:tt)* })?
            $(types { $($types:tt)* })?
            $(methods { $($methods:tt)* })?
        }
    ) => {
        cordl_layout! { $kind $generics $name $parent { $($($fields)*)? } }
        cordl_traits! { $kind $generics $name $parent, $ns, $cs }
        $(cordl_accessors! { $generics $name { $($accessors)* } })?

        // Not expanded at all in a build that only needs the definition.
        #[cfg(feature = $feature)]
        cordl_members! {
            $kind $generics $generics $name
            { $($($consts)*)? }
            { $($($types)*)? }
            { $($($methods)*)? }
        }
        // The overridable methods of an interface or an abstract class, as a
        // trait implementations (such as merge-rs's types) can be bound to.
        #[cfg(all(feature = $feature, feature = "traits"))]
        cordl_contract! {
            $contract $kind $generics
            { $($($methods)*)? }
        }
        $($(
            #[cfg(feature = $feature)]
            cordl_iface!($kind $generics $name => $iface);
        )*)?
    };
}

/// The `struct` itself. A generic type gets a marker, because C# types need
/// not use their parameters. Others do not, so that a struct with only
/// public fields can be written as a literal.
macro_rules! cordl_layout {
    (struct [] $name:ident [packed = $packed:literal] { $($fields:tt)* }) => {
        cordl_packed! { [] $name $packed { $($fields)* } }
    };
    (struct [$($g:ident),+] $name:ident [packed = $packed:literal] { $($fields:tt)* }) => {
        cordl_packed! { [$($g),+] $name $packed {
            $($fields)*
            __cordl_phantom: ::std::marker::PhantomData<($($g,)+)>,
        } }
    };
    (struct $generics:tt $name:ident [default = zeroed] $fields:tt) => {
        cordl_layout! { zeroed_struct $generics $name [] $fields }
    };
    // The parent stores a type parameter, so its end is not known here. With
    // its fields repeated, `repr(C)` places the class's own the way IL2CPP
    // does: each one right after the last, at its alignment.
    ($kind:ident $generics:tt $name:ident [
        $parent:ty, $start:literal { $($parent_field:ident : $parent_ty:ty),* $(,)? }
    ] { $($fields:tt)* }) => {
        cordl_layout! { $kind $generics $name [] {
            __cordl_parent: [$parent; 0],
            __cordl_parent_fields: ::std::mem::MaybeUninit<[u8; $start]>,
            $($parent_field: ::std::mem::MaybeUninit<$parent_ty>,)*
            $($fields)*
        } }
    };
    // IL2CPP can place the first fields of a class in the padding at the end
    // of its parent, where Rust never places a field after a struct. So keep
    // only the bytes up to them, and the parent's alignment.
    ($kind:ident $generics:tt $name:ident [$parent:ty, $fields_at:literal] { $($fields:tt)* }) => {
        cordl_layout! { $kind $generics $name [] {
            __cordl_parent: [$parent; 0],
            __cordl_parent_fields: ::std::mem::MaybeUninit<[u8; $fields_at]>,
            $($fields)*
        } }
    };
    ($kind:ident $generics:tt $name:ident [$parent:ty] { $($fields:tt)* }) => {
        cordl_layout! { $kind $generics $name [] { __cordl_parent: $parent, $($fields)* } }
    };
    ($kind:ident [] $name:ident [] { $($fields:tt)* }) => {
        cordl_derive! { $kind
            pub struct $name { $($fields)* }
        }
    };
    ($kind:ident [$($g:ident),+] $name:ident [] {
        $($vis:vis $field:ident : $ty:ty),* $(,)?
    }) => {
        cordl_derive! { $kind
            pub struct $name<$($g: ::libil2cpp::Type),+> {
                $($vis $field: $ty,)*
                __cordl_phantom: ::std::marker::PhantomData<($($g,)+)>,
            }
        }
    };
}

/// A struct with a `Pack`. The usual derives take references to the fields,
/// which a packed struct can't give, so these copy each field out first.
macro_rules! cordl_packed {
    ([$($g:ident),*] $name:ident $packed:literal {
        $($vis:vis $field:ident : $ty:ty),* $(,)?
    }) => {
        #[cfg_attr(feature = "derive_Default", derive(Default))]
        #[repr(C, packed($packed))]
        pub struct $name<$($g: ::libil2cpp::Type),*> {
            $($vis $field: $ty,)*
        }
        #[cfg(feature = "derive_Debug")]
        impl<$($g: ::libil2cpp::Type + ::std::fmt::Debug),*> ::std::fmt::Debug for $name<$($g),*> {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.debug_struct(::std::stringify!($name))
                    $(.field(::std::stringify!($field), &cordl_read_field!(self.$field)))*
                    .finish()
            }
        }
        #[cfg(feature = "derive_Clone")]
        impl<$($g: ::libil2cpp::Type + ::std::clone::Clone),*> ::std::clone::Clone for $name<$($g),*> {
            fn clone(&self) -> Self {
                // SAFETY: C# structs are plain data, which it copies the same way.
                unsafe { ::std::ptr::read(self) }
            }
        }
        #[cfg(feature = "derive_PartialEq")]
        impl<$($g: ::libil2cpp::Type + ::std::cmp::PartialEq),*> ::std::cmp::PartialEq for $name<$($g),*> {
            fn eq(&self, other: &Self) -> bool {
                true $(&& cordl_read_field!(self.$field) == cordl_read_field!(other.$field))*
            }
        }
    };
}

/// Copies a field out of a packed struct.
macro_rules! cordl_read_field {
    ($this:ident.$field:ident) => {
        // SAFETY: the pointer is valid, and C# fields are plain data.
        unsafe { (&raw const $this.$field).read_unaligned() }
    };
}

/// The fields of a struct with an explicit layout.
macro_rules! cordl_accessors {
    ([$($g:ident),*] $name:ident {
        $($safety:ident fn $getter:ident, $setter:ident : $ty:ty = $offset:literal;)*
    }) => {
        impl<$($g: ::libil2cpp::Type),*> $name<$($g),*> {
            $(
                cordl_getter! { $safety $getter $ty, $offset }
                #[inline]
                pub fn $setter(&mut self, value: $ty) {
                    const {
                        assert!($offset + ::std::mem::size_of::<$ty>() <= ::std::mem::size_of::<Self>())
                    };
                    // SAFETY: the field is inside the struct, which has no drop glue.
                    unsafe { (&raw mut *self).byte_add($offset).cast::<$ty>().write_unaligned(value) }
                }
            )*
        }
    };
}

macro_rules! cordl_getter {
    (safe $getter:ident $ty:ty, $offset:literal) => {
        #[inline]
        pub fn $getter(&self) -> $ty {
            // SAFETY: the value is always valid.
            unsafe { cordl_read_at!(self, $ty, $offset) }
        }
    };
    (unsafe $getter:ident $ty:ty, $offset:literal) => {
        /// # Safety
        /// The bytes of the field must hold a valid value of its type. Another
        /// field can share them, or they can be zero when that isn't valid.
        #[inline]
        pub unsafe fn $getter(&self) -> $ty {
            // SAFETY: the caller checks that the value is valid.
            unsafe { cordl_read_at!(self, $ty, $offset) }
        }
    };
}

/// Copies the field at an offset, which C# doesn't have to align.
macro_rules! cordl_read_at {
    ($this:ident, $ty:ty, $offset:literal) => {{
        const { assert!($offset + ::std::mem::size_of::<$ty>() <= ::std::mem::size_of::<Self>()) };
        (&raw const *$this).byte_add($offset).cast::<$ty>().read_unaligned()
    }};
}

/// The derives of each kind, which are off by default to save compile time.
macro_rules! cordl_derive {
    (class $($item:tt)*) => {
        #[cfg_attr(feature = "derive_Debug", derive(Debug))]
        #[repr(C)]
        $($item)*
    };
    (interface $($item:tt)*) => {
        cordl_derive! { class $($item)* }
    };
    (struct $($item:tt)*) => {
        cordl_derive! { zeroed_struct
            #[cfg_attr(feature = "derive_Default", derive(Default))]
            $($item)*
        }
    };
    // Has its own `Default`.
    (zeroed_struct $($item:tt)*) => {
        #[cfg_attr(feature = "derive_Debug", derive(Debug))]
        #[cfg_attr(feature = "derive_Clone", derive(Clone))]
        #[cfg_attr(feature = "derive_PartialEq", derive(PartialEq))]
        #[repr(C)]
        $($item)*
    };
    (enum $($item:tt)*) => {
        #[cfg_attr(feature = "derive_Debug", derive(Debug))]
        #[cfg_attr(feature = "derive_Clone", derive(Clone))]
        #[cfg_attr(feature = "derive_Copy", derive(Copy))]
        #[cfg_attr(feature = "derive_PartialEq", derive(PartialEq))]
        #[cfg_attr(feature = "derive_Eq", derive(Eq))]
        #[cfg_attr(feature = "derive_Default", derive(Default))]
        $($item)*
    };
}

/// A C# enum. The first constant is the default.
macro_rules! cordl_enum {
    // Rust forbids `#[repr(u8)]` on an enum with no variants, and C# allows
    // an enum with no constants, such as `System.ByteEnum`.
    ([] $name:ident : $repr:ident {}) => {
        cordl_derive! { enum
            #[repr(transparent)]
            pub struct $name(pub $repr);
        }
    };
    ([] $name:ident : $repr:ident {
        $first:ident = $first_value:literal $(=> $first_cs:literal)?
        $(, $variant:ident = $value:literal $(=> $cs:literal)?)* $(,)?
        $(; $($alias:ident = $target:ident $(=> $alias_cs:literal)?),* $(,)?)?
    }) => {
        cordl_derive! { enum
            #[repr($repr)]
            pub enum $name {
                #[cfg_attr(feature = "derive_Default", default)]
                $first = $first_value,
                $($variant = $value,)*
            }
        }
        $(
            impl $name {
                $(pub const $alias: Self = Self::$target;)*
            }
        )?
        #[cfg(feature = "enum_names")]
        cordl_enum_names! {
            $name: $repr
            { $first = $first_value $(=> $first_cs)?, $($variant = $value $(=> $cs)?,)* }
            { $($($alias = $target $(=> $alias_cs)?,)*)? }
        }
    };
    // An enum nested in a generic class inherits its type parameters, which
    // a Rust enum could only hold in a variant.
    ([$($g:ident),+] $name:ident : $repr:ident {
        $($variant:ident = $value:literal $(=> $cs:literal)?),* $(,)?
        $(; $($alias:ident = $target:ident $(=> $alias_cs:literal)?),* $(,)?)?
    }) => {
        cordl_derive! { enum
            #[repr(transparent)]
            pub struct $name<$($g: ::libil2cpp::Type),+>(
                pub $repr,
                pub ::std::marker::PhantomData<fn() -> ($($g,)+)>,
            );
        }
        impl<$($g: ::libil2cpp::Type),+> $name<$($g),+> {
            $(pub const $variant: Self = Self($value, ::std::marker::PhantomData);)*
            $($(pub const $alias: Self = Self::$target;)*)?
        }
    };
}

/// Conversions between an enum and the names and values of its constants.
macro_rules! cordl_enum_names {
    (
        $name:ident: $repr:ident
        { $($variant:ident = $value:literal $(=> $cs:literal)?,)* }
        { $($alias:ident = $target:ident $(=> $alias_cs:literal)?,)* }
    ) => {
        impl $name {
            /// Every value once, in the order of `Enum.GetValues` in C#.
            #[inline]
            pub fn values() -> impl DoubleEndedIterator<Item = Self> + ExactSizeIterator {
                [$(Self::$variant),*].into_iter()
            }
            /// The C# name. If several constants have the value, it is the one
            /// that comes first in the alphabet.
            #[inline]
            pub fn name(&self) -> &'static str {
                match self {
                    $(Self::$variant => cordl_cs_name!($variant $($cs)?),)*
                }
            }
            /// The constant with this C# name, like `Enum.Parse`.
            #[inline]
            pub fn from_name(name: &str) -> ::std::option::Option<Self> {
                $(if name == cordl_cs_name!($variant $($cs)?) {
                    return ::std::option::Option::Some(Self::$variant);
                })*
                $(if name == cordl_cs_name!($alias $($alias_cs)?) {
                    return ::std::option::Option::Some(Self::$target);
                })*
                ::std::option::Option::None
            }
            /// The constant with this value.
            #[inline]
            pub fn from_value(value: $repr) -> ::std::option::Option<Self> {
                match value {
                    $($value => ::std::option::Option::Some(Self::$variant),)*
                    _ => ::std::option::Option::None,
                }
            }
        }
        impl ::std::fmt::Display for $name {
            #[inline]
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.pad(self.name())
            }
        }
        impl ::std::str::FromStr for $name {
            type Err = $crate::__cordl::UnknownEnumName;
            #[inline]
            fn from_str(name: &str) -> ::std::result::Result<Self, Self::Err> {
                Self::from_name(name).ok_or_else(|| $crate::__cordl::UnknownEnumName {
                    enum_name: ::std::stringify!($name),
                    name: name.to_owned(),
                })
            }
        }
    };
}

/// The C# name of a constant, which is only given if it is not the Rust name.
macro_rules! cordl_cs_name {
    ($name:ident) => {
        ::std::stringify!($name)
    };
    ($name:ident $cs:literal) => {
        $cs
    };
}

/// The trait impls that need only the definition.
macro_rules! cordl_traits {
    (struct [$($g:ident),*] $name:ident [default = zeroed], $ns:literal, $cs:literal) => {
        cordl_traits!(struct [$($g),*] $name [], $ns, $cs);
        impl<$($g: ::libil2cpp::Type),*> ::std::default::Default for $name<$($g),*> {
            /// All zeros, like `default` in C#.
            fn default() -> Self {
                // SAFETY: cordl checks that zero is valid for every field.
                unsafe { ::std::mem::zeroed() }
            }
        }
    };
    (struct [$($g:ident),*] $name:ident [$(packed = $packed:literal)?], $ns:literal, $cs:literal) => {
        cordl_value_type!([$($g),*] $name<$($g),*>, $ns, $cs);
        cordl_this_arg!([$($g),*] $name<$($g),*>);
    };
    (
        $kind:ident [$($g:ident),*] $name:ident [$parent:ty $(, $offset:literal $($parent_fields:tt)?)?],
        $ns:literal, $cs:literal
    ) => {
        cordl_ref_type!([$($g),*] $name<$($g),*>, $ns, $cs);
        cordl_parent!([$($g),*] $name<$($g),*> => $parent);
    };
}

/// The constants, nested types and methods.
///
/// Takes the generics twice: a list can't be repeated inside the repetition
/// over the methods, but a single token tree can.
macro_rules! cordl_members {
    (
        $kind:ident $generics:tt [$($g:ident),*] $name:ident
        { $($const:ident : $const_ty:ty = $value:expr;)* }
        { $(
            $(#[$attr:meta])*
            $vis:vis $nested:ident $(<$($nested_g:ident),+>)? = $nested_ty:ty;
        )* }
        { $(
            $method_kind:ident $(($slot:literal))? fn $method:ident $(<$($method_g:ident),+>)?
            ($($param:ident : $param_ty:ty),* $(,)?)
            $(-> $ret:ty $(as $ref_ret:ty)?)? $(= $method_cs:literal)?;
        )* }
    ) => {
        impl<$($g: ::libil2cpp::Type),*> $name<$($g),*> {
            $(pub const $const: $const_ty = $value;)*
            $(
                $(#[$attr])*
                $vis type $nested<$($($nested_g: ::libil2cpp::Type),+)?> = $nested_ty;
            )*
            $(cordl_method! {
                $kind $generics $method_kind [$($slot)?]
                $method [$($($method_g),+)?] ($($param: $param_ty),*) [$($ret)?] [$($method_cs)?]
            })*
        }
        cordl_try_cast! { $kind $generics $name }
    };
}

/// One method: `kind [type generics] inst|static|virtual|ctor [slot] name
/// [method generics] (params) [return type] [C# name]`.
///
/// Each is `#[inline]`, so rustc compiles it only in the crates that call
/// it, not for every enabled type in the bindings crate. `Self` is the
/// generated type, and the `_`s are inferred from the signature.
macro_rules! cordl_method {
    // An abstract method has no body of its own, but every object's vtable
    // has an override, so it is called like a virtual one.
    ($kind:ident $g:tt abstract $slot:tt $name:ident $mg:tt $params:tt $ret:tt $cs:tt) => {
        cordl_method! { $kind $g virtual $slot $name $mg $params $ret $cs }
    };
    // Fill in what the call left out, then match again.
    ($kind:ident $g:tt $method_kind:ident $slot:tt $name:ident $mg:tt $params:tt $ret:tt []) => {
        cordl_method! {
            $kind $g $method_kind $slot $name $mg $params $ret [::std::stringify!($name)]
        }
    };
    ($kind:ident $g:tt ctor $slot:tt $name:ident $mg:tt $params:tt [] $cs:tt) => {
        cordl_method! {
            $kind $g ctor $slot $name $mg $params [::libil2cpp::Gc<Self>] $cs
        }
    };
    ($kind:ident $g:tt $method_kind:ident $slot:tt $name:ident $mg:tt $params:tt [] $cs:tt) => {
        cordl_method! {
            $kind $g $method_kind $slot $name $mg $params [::libil2cpp::Void] $cs
        }
    };

    (
        $kind:ident [$($g:ident),*] inst [] $name:ident [$($mg:ident),*]
        ($($param:ident : $param_ty:ty),*) [$ret:ty] [$cs:expr]
    ) => {
        #[inline]
        pub fn $name<$($mg),*>(&mut self, $($param: $param_ty),*) -> ::libil2cpp::Result<$ret>
        where
            $($g: $crate::__cordl::CordlArg,)*
            $($mg: $crate::__cordl::CordlArg,)*
        {
            cordl_method_cache!(__CORDL_CACHE [$($g)* $($mg)*]);
            $crate::__cordl::call::<Self, ($($mg),*), _, _, _, _>(
                &__CORDL_CACHE, false, $cs, self, ($($param),*),
            )
        }
    };
    (
        $kind:ident [$($g:ident),*] static [] $name:ident [$($mg:ident),*]
        ($($param:ident : $param_ty:ty),*) [$ret:ty] [$cs:expr]
    ) => {
        #[inline]
        pub fn $name<$($mg),*>($($param: $param_ty),*) -> ::libil2cpp::Result<$ret>
        where
            $($g: $crate::__cordl::CordlArg,)*
            $($mg: $crate::__cordl::CordlArg,)*
        {
            cordl_method_cache!(__CORDL_CACHE [$($g)* $($mg)*]);
            $crate::__cordl::call::<Self, ($($mg),*), _, _, _, _>(
                &__CORDL_CACHE, true, $cs, (), ($($param),*),
            )
        }
    };
    (
        $kind:ident [$($g:ident),*] ctor [] $name:ident [$($mg:ident),*]
        ($($param:ident : $param_ty:ty),*) [$ret:ty] [$cs:expr]
    ) => {
        #[inline]
        pub fn $name<$($mg),*>($($param: $param_ty),*) -> ::libil2cpp::Result<$ret>
        where
            $($g: $crate::__cordl::CordlArg,)*
            $($mg: $crate::__cordl::CordlArg,)*
        {
            cordl_method_cache!(__CORDL_CACHE [$($g)* $($mg)*]);
            $crate::__cordl::construct::<Self, ($($mg),*), _, _>(&__CORDL_CACHE, ($($param),*))
        }
    };
    // Virtual calls look the method up every call, so they have no cache. A
    // value type has no object header to read the runtime class from.
    (
        struct [$($g:ident),*] virtual [$slot:literal] $name:ident [$($mg:ident),*]
        ($($param:ident : $param_ty:ty),*) [$ret:ty] [$cs:expr]
    ) => {
        #[inline]
        pub fn $name<$($mg),*>(&mut self, $($param: $param_ty),*) -> ::libil2cpp::Result<$ret>
        where
            $($g: $crate::__cordl::CordlArg,)*
            $($mg: $crate::__cordl::CordlArg,)*
        {
            $crate::__cordl::call_virtual_value::<Self, ($($mg),*), _, _, _, _>(
                $slot, $cs, self, ($($param),*),
            )
        }
    };
    (
        $kind:ident [$($g:ident),*] virtual [$slot:literal] $name:ident [$($mg:ident),*]
        ($($param:ident : $param_ty:ty),*) [$ret:ty] [$cs:expr]
    ) => {
        #[inline]
        pub fn $name<$($mg),*>(&mut self, $($param: $param_ty),*) -> ::libil2cpp::Result<$ret>
        where
            $($g: $crate::__cordl::CordlArg,)*
            $($mg: $crate::__cordl::CordlArg,)*
        {
            $crate::__cordl::call_virtual::<Self, ($($mg),*), _, _, _>(
                $slot, $cs, self, ($($param),*),
            )
        }
    };
}

/// The method's own cache `static`. With generics, of the type or of the
/// method, it caches per instantiation: a `static` in a generic function is
/// shared by all of them.
macro_rules! cordl_method_cache {
    ($cache:ident []) => {
        static $cache: $crate::__cordl::M = $crate::__cordl::M::new();
    };
    ($cache:ident [$($g:ident)+]) => {
        static $cache: $crate::__cordl::GM = $crate::__cordl::GM::new();
    };
}

/// The overridable methods of an interface or abstract class, as a trait
/// named `<Type>_Methods`. The bindings never implement it: it is the
/// contract for implementing the C# type in Rust (such as with merge-rs),
/// where a missing override of an abstract method fails to compile.
///
/// A class's own virtuals get default bodies, since overriding them is
/// optional. A default body never runs: the runtime dispatches through the
/// vtable, which points at the game's or the implementation's method.
///
/// The trait is not named like the type: traits and structs share one
/// namespace, and every type of a namespace is re-exported from it.
macro_rules! cordl_contract {
    ([] $($rest:tt)*) => {};
    ([$contract:ident] class $generics:tt $methods:tt) => {
        cordl_contract_trait! { class $generics $contract $methods }
    };
    ([$contract:ident] interface $generics:tt $methods:tt) => {
        cordl_contract_trait! { interface $generics $contract $methods }
    };
}

macro_rules! cordl_contract_trait {
    ($mode:ident [] $contract:ident $methods:tt) => {
        pub trait $contract {
            cordl_contract_items! { $mode $methods }
        }
    };
    ($mode:ident [$($g:ident),+] $contract:ident $methods:tt) => {
        pub trait $contract<$($g: $crate::__cordl::CordlArg),+> {
            cordl_contract_items! { $mode $methods }
        }
    };
}

macro_rules! cordl_contract_items {
    ($mode:ident { $(
        $method_kind:ident $(($slot:literal))? fn $method:ident $(<$($method_g:ident),+>)?
        ($($param:ident : $param_ty:ty),* $(,)?)
        $(-> $ret:ty $(as $ref_ret:ty)?)? $(= $method_cs:literal)?;
    )* }) => {
        $(cordl_contract_method! {
            $mode $method_kind $method [$($($method_g),+)?] ($($param: $param_ty),*)
            [$($ret $(as $ref_ret)?)?]
        })*
    };
}

macro_rules! cordl_contract_method {
    // Whoever implements a `ref` method returns the reference.
    ($mode:ident $method_kind:ident $name:ident $mg:tt $params:tt [$ret:ty as $ref_ret:ty]) => {
        cordl_contract_method! { $mode $method_kind $name $mg $params [$ref_ret] }
    };
    // A method without a vtable slot is not overridable.
    ($mode:ident inst $($rest:tt)*) => {};
    ($mode:ident static $($rest:tt)*) => {};
    ($mode:ident ctor $($rest:tt)*) => {};
    // An abstract method has no body, so every implementation needs one.
    ($mode:ident abstract $name:ident $mg:tt $params:tt $ret:tt) => {
        cordl_contract_sig! { require $name $mg $params $ret }
    };
    // The virtuals of an interface, which an interface always declares
    // without a body, are required too.
    (interface virtual $name:ident $mg:tt $params:tt $ret:tt) => {
        cordl_contract_sig! { require $name $mg $params $ret }
    };
    // A class's own virtuals have bodies, so an override is optional.
    (class virtual $name:ident $mg:tt $params:tt $ret:tt) => {
        cordl_contract_sig! { default $name $mg $params $ret }
    };
}

/// One trait method: the signature, and for `default` a body that cannot
/// answer the call. `[$($g:ident),+]` lists the method's own generics.
macro_rules! cordl_contract_sig {
    (require $name:ident [] ($($param:ident : $param_ty:ty),*) []) => {
        fn $name(&mut self $(, $param: $param_ty)*);
    };
    (require $name:ident [] ($($param:ident : $param_ty:ty),*) [$ret:ty]) => {
        fn $name(&mut self $(, $param: $param_ty)*) -> $ret;
    };
    (require $name:ident [$($mg:ident),+] ($($param:ident : $param_ty:ty),*) []) => {
        fn $name<$($mg: $crate::__cordl::CordlArg),*>(&mut self $(, $param: $param_ty)*);
    };
    (require $name:ident [$($mg:ident),+] ($($param:ident : $param_ty:ty),*) [$ret:ty]) => {
        fn $name<$($mg: $crate::__cordl::CordlArg),*>(&mut self $(, $param: $param_ty)*) -> $ret;
    };
    (default $name:ident [] ($($param:ident : $param_ty:ty),*) []) => {
        fn $name(&mut self $(, $param: $param_ty)*) {
            let _ = ($($param,)*);
            unimplemented!("cordl: `{}` is only a contract for overriding", ::core::stringify!($name));
        }
    };
    (default $name:ident [] ($($param:ident : $param_ty:ty),*) [$ret:ty]) => {
        fn $name(&mut self $(, $param: $param_ty)*) -> $ret {
            let _ = ($($param,)*);
            unimplemented!("cordl: `{}` is only a contract for overriding", ::core::stringify!($name));
        }
    };
    (default $name:ident [$($mg:ident),+] ($($param:ident : $param_ty:ty),*) []) => {
        fn $name<$($mg: $crate::__cordl::CordlArg),*>(&mut self $(, $param: $param_ty)*) {
            let _ = ($($param,)*);
            unimplemented!("cordl: `{}` is only a contract for overriding", ::core::stringify!($name));
        }
    };
    (default $name:ident [$($mg:ident),+] ($($param:ident : $param_ty:ty),*) [$ret:ty]) => {
        fn $name<$($mg: $crate::__cordl::CordlArg),*>(&mut self $(, $param: $param_ty)*) -> $ret {
            let _ = ($($param,)*);
            unimplemented!("cordl: `{}` is only a contract for overriding", ::core::stringify!($name));
        }
    };
}

/// Casts from any object to an interface. Unlike [`cordl_iface!`], the
/// object's class is not known here, so they check it at runtime.
macro_rules! cordl_try_cast {
    (interface [$($g:ident),*] $name:ident) => {
        impl<$($g: ::libil2cpp::Type),*> $name<$($g),*> {
            #[inline]
            pub fn try_cast(
                object: &::libil2cpp::Il2CppObject,
            ) -> ::std::option::Option<&Self> {
                <Self as ::libil2cpp::Type>::class()
                    .is_assignable_from(object.class())
                    .then(|| unsafe { &*::std::ptr::from_ref(object).cast::<Self>() })
            }
            #[inline]
            pub fn try_cast_mut(
                object: &mut ::libil2cpp::Il2CppObject,
            ) -> ::std::option::Option<&mut Self> {
                <Self as ::libil2cpp::Type>::class()
                    .is_assignable_from(object.class())
                    .then(|| unsafe { &mut *::std::ptr::from_mut(object).cast::<Self>() })
            }
        }
    };
    ($kind:ident $generics:tt $name:ident) => {};
}

/// `Type::class`, cached once, or per instantiation for a generic class.
///
/// The `fn`s these glue macros write are `#[inline]`, like the generated
/// methods: they compile only in the crates that call them.
macro_rules! cordl_class_fn {
    ([] $ns:literal, $name:literal) => {
        #[inline]
        fn class() -> &'static ::libil2cpp::Il2CppClass {
            static CLASS: $crate::__cordl::ClassCache = $crate::__cordl::ClassCache::new();
            $crate::__cordl::class(&CLASS, $ns, $name)
        }
    };
    ([$($g:ident),+] $ns:literal, $name:literal) => {
        #[inline]
        fn class() -> &'static ::libil2cpp::Il2CppClass {
            static CLASS: $crate::__cordl::GenericClassCache =
                $crate::__cordl::GenericClassCache::new();
            $crate::__cordl::generic_class::<Self, ($($g),+)>(&CLASS, $ns, $name)
        }
    };
}

/// `Type` for a C# reference type (class or interface).
///
/// `[T, U]` lists the type's generic parameters (empty if it has none).
/// The other glue macros take them the same way.
macro_rules! cordl_ref_type {
    ([$($g:ident),*] $ty:ty, $ns:literal, $name:literal) => {
        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::Type for $ty {
            type Held<'a> = ::std::option::Option<&'a mut Self>;
            type HeldRaw = *mut Self;
            const HAS_HEADER: bool = true;
            const NAMESPACE: &'static str = $ns;
            const CLASS_NAME: &'static str = $name;

            cordl_class_fn!([$($g),*] $ns, $name);

            #[inline]
            fn matches_reference_argument(ty: &::libil2cpp::Il2CppType) -> bool {
                ty.class()
                    .is_assignable_from(<Self as ::libil2cpp::Type>::class())
            }
            #[inline]
            fn matches_value_argument(_: &::libil2cpp::Il2CppType) -> bool {
                false
            }
            #[inline]
            fn matches_reference_parameter(ty: &::libil2cpp::Il2CppType) -> bool {
                <Self as ::libil2cpp::Type>::class().is_assignable_from(ty.class())
            }
            #[inline]
            fn matches_value_parameter(_: &::libil2cpp::Il2CppType) -> bool {
                false
            }
        }
    };
}

/// `Type`, `Argument`, `Parameter`, `Returned` and `Return` for a C# value
/// type or enum.
macro_rules! cordl_value_type {
    ([$($g:ident),*] $ty:ty, $ns:literal, $name:literal) => {
        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::Type for $ty {
            type Held<'a> = Self;
            type HeldRaw = Self;
            const NAMESPACE: &'static str = $ns;
            const CLASS_NAME: &'static str = $name;

            cordl_class_fn!([$($g),*] $ns, $name);

            #[inline]
            fn matches_value_argument(ty: &::libil2cpp::Il2CppType) -> bool {
                !ty.is_ref()
                    && ty
                        .class()
                        .is_assignable_from(<Self as ::libil2cpp::Type>::class())
            }
            #[inline]
            fn matches_reference_argument(ty: &::libil2cpp::Il2CppType) -> bool {
                ty.is_ref()
                    && ty
                        .class()
                        .is_assignable_from(<Self as ::libil2cpp::Type>::class())
            }
            #[inline]
            fn matches_value_parameter(ty: &::libil2cpp::Il2CppType) -> bool {
                !ty.is_ref()
                    && <Self as ::libil2cpp::Type>::class()
                        .is_assignable_from(ty.class())
            }
            #[inline]
            fn matches_reference_parameter(ty: &::libil2cpp::Il2CppType) -> bool {
                ty.is_ref()
                    && <Self as ::libil2cpp::Type>::class()
                        .is_assignable_from(ty.class())
            }
        }

        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::Argument for $ty {
            type Type = Self;
            #[inline]
            fn matches(ty: &::libil2cpp::Il2CppType) -> bool {
                <Self as ::libil2cpp::Type>::matches_value_argument(ty)
            }
            #[inline]
            fn class() -> &'static ::libil2cpp::Il2CppClass {
                <Self as ::libil2cpp::Type>::class()
            }
            #[inline]
            fn invokable(&mut self) -> *mut ::std::ffi::c_void {
                self as *mut Self as *mut ::std::ffi::c_void
            }
        }

        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::Parameter for $ty {
            type Actual = Self;
            #[inline]
            fn matches(ty: &::libil2cpp::Il2CppType) -> bool {
                <Self as ::libil2cpp::Type>::matches_value_parameter(ty)
            }
            #[inline]
            fn class() -> &'static ::libil2cpp::Il2CppClass {
                <Self as ::libil2cpp::Type>::class()
            }
            #[inline]
            fn from_actual(actual: Self) -> Self {
                actual
            }
            #[inline]
            fn into_actual(self) -> Self {
                self
            }
        }

        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::Returned for $ty {
            type Type = Self;
            #[inline]
            fn matches(ty: &::libil2cpp::Il2CppType) -> bool {
                <Self as ::libil2cpp::Type>::matches_returned(ty)
            }
            #[inline]
            fn from_object(object: ::std::option::Option<&mut ::libil2cpp::Il2CppObject>) -> Self {
                unsafe {
                    ::libil2cpp::raw::unbox(::libil2cpp::WrapRaw::raw(
                        object.unwrap(),
                    ))
                }
            }
        }

        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::Return for $ty {
            type Actual = Self;
            #[inline]
            fn matches(ty: &::libil2cpp::Il2CppType) -> bool {
                <Self as ::libil2cpp::Type>::matches_return(ty)
            }
            #[inline]
            fn into_actual(self) -> Self {
                self
            }
            #[inline]
            fn from_actual(actual: Self) -> Self {
                actual
            }
        }
    };
}

/// `ThisArgument` for a C# struct, so its methods can be called on it.
macro_rules! cordl_this_arg {
    ([$($g:ident),*] $ty:ty) => {
        unsafe impl<$($g: ::libil2cpp::Type),*> ::libil2cpp::ThisArgument for $ty {
            type Type = Self;
            #[inline]
            fn matches_method(method: &::libil2cpp::MethodInfo) -> bool {
                <Self as ::libil2cpp::Type>::matches_this_argument(method)
            }
            #[inline]
            fn invokable(&mut self) -> *mut ::std::ffi::c_void {
                <&mut Self as ::libil2cpp::ThisArgument>::invokable(&mut &mut *self)
            }
        }
    };
}

/// `Deref`/`DerefMut` to the parent class, and `AsRef`/`AsMut<Il2CppObject>`
/// through it. libil2cpp implements `RefType` for any type with those.
///
/// The parent starts where the object does. A field of the object can be in
/// the parent's padding (see [`cordl_layout!`]), so do not write a whole
/// parent through the `&mut`, such as with `std::mem::swap`.
macro_rules! cordl_parent {
    ([$($g:ident),*] $ty:ty => $parent:ty) => {
        impl<$($g: ::libil2cpp::Type),*> ::std::ops::Deref for $ty {
            type Target = $parent;
            #[inline]
            fn deref(&self) -> &$parent {
                const { assert!(::std::mem::size_of::<Self>() >= ::std::mem::size_of::<$parent>()) };
                unsafe { &*::std::ptr::from_ref(self).cast::<$parent>() }
            }
        }
        impl<$($g: ::libil2cpp::Type),*> ::std::ops::DerefMut for $ty {
            #[inline]
            fn deref_mut(&mut self) -> &mut $parent {
                const { assert!(::std::mem::size_of::<Self>() >= ::std::mem::size_of::<$parent>()) };
                unsafe { &mut *::std::ptr::from_mut(self).cast::<$parent>() }
            }
        }
        impl<$($g: ::libil2cpp::Type),*> ::std::convert::AsRef<::libil2cpp::Il2CppObject> for $ty {
            #[inline]
            fn as_ref(&self) -> &::libil2cpp::Il2CppObject {
                <$parent as ::std::convert::AsRef<::libil2cpp::Il2CppObject>>::as_ref(self)
            }
        }
        impl<$($g: ::libil2cpp::Type),*> ::std::convert::AsMut<::libil2cpp::Il2CppObject> for $ty {
            #[inline]
            fn as_mut(&mut self) -> &mut ::libil2cpp::Il2CppObject {
                <$parent as ::std::convert::AsMut<::libil2cpp::Il2CppObject>>::as_mut(self)
            }
        }
    };
}

/// `AsRef`/`AsMut` to an interface the type implements. The metadata says
/// the type implements it, so reinterpreting the reference is sound. C# only
/// has an interface reference to a struct once it is boxed.
macro_rules! cordl_iface {
    (struct [$($g:ident),*] $name:ident => $iface:ty) => {
        cordl_iface!([$($g),*] ::libil2cpp::BoxedValue<$name<$($g),*>> => $iface);
    };
    ($kind:ident [$($g:ident),*] $name:ident => $iface:ty) => {
        cordl_iface!([$($g),*] $name<$($g),*> => $iface);
    };
    ([$($g:ident),*] $ty:ty => $iface:ty) => {
        impl<$($g: ::libil2cpp::Type),*> ::std::convert::AsRef<$iface> for $ty {
            #[inline]
            fn as_ref(&self) -> &$iface {
                unsafe { ::std::mem::transmute(self) }
            }
        }
        impl<$($g: ::libil2cpp::Type),*> ::std::convert::AsMut<$iface> for $ty {
            #[inline]
            fn as_mut(&mut self) -> &mut $iface {
                unsafe { ::std::mem::transmute(self) }
            }
        }
    };
}
