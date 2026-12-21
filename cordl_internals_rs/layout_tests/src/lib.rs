//! Checks that the generated structs have the memory layout IL2CPP gives
//! them, by using `bs_cordl` the way a mod does. Run `cargo test` here.
//!
//! cordl writes this crate. `tests/layouts.rs` holds the offsets and sizes
//! read from the game binary; the other files come from
//! `cordl_internals_rs/layout_tests/` in cordl.

/// One checked number: what it is, the value IL2CPP has, the value Rust has.
pub type Row = (&'static str, usize, usize);

/// Panics with every row that differs, so one run shows the whole problem.
#[track_caller]
pub fn check(class: &str, rows: &[Row]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter(|(_, expected, actual)| expected != actual)
        .map(|(what, expected, actual)| {
            format!("  {what}: expected {expected:#x}, got {actual:#x}")
        })
        .collect();
    assert!(wrong.is_empty(), "wrong layout of {class}\n{}", wrong.join("\n"));
}

/// Fails to compile unless `T` derefs to `P`.
pub fn assert_parent<T, P>()
where
    T: std::ops::Deref<Target = P>,
{
}

/// A test that a type has the given size, parent class and field offsets.
///
/// ```ignore
/// layout! {
///     fn hmui_foo("HMUI.Foo"): bs_cordl::HMUI::Foo => bs_cordl::HMUI::Bar {
///         size = 0x28;
///         _count: 0x20,
///     }
/// }
/// ```
#[macro_export]
macro_rules! layout {
    (
        fn $test:ident($class:literal): $ty:ty $(=> $parent:ty)? {
            size = $size:literal;
            $($field:ident: $offset:literal,)*
        }
    ) => {
        #[test]
        fn $test() {
            $($crate::assert_parent::<$ty, $parent>();)?
            $crate::check($class, &[
                ("size", $size, ::std::mem::size_of::<$ty>()),
                $((stringify!($field), $offset, ::std::mem::offset_of!($ty, $field)),)*
            ]);
        }
    };
}

/// Checks that `$field` comes right after `$last`, the last field of the
/// parent. IL2CPP puts it there even if that is in the parent's padding.
#[macro_export]
macro_rules! check_follows {
    ($class:ty, $field:ident: $ty:ty, after $parent:ty, $last:ident: $last_ty:ty) => {
        $crate::check(
            stringify!($class),
            &[(
                stringify!($field),
                (::std::mem::offset_of!($parent, $last) + ::std::mem::size_of::<$last_ty>())
                    .next_multiple_of(::std::mem::align_of::<$ty>()),
                ::std::mem::offset_of!($class, $field),
            )],
        )
    };
}
