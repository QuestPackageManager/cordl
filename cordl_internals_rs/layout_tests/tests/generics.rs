//! Layouts of generic types. The game binary has no table for these, so the
//! numbers are written by hand from the C# declarations.

use std::mem::{align_of, offset_of, size_of, zeroed};

use bs_cordl::System::{
    Collections::Generic::{KeyValuePair_2, List_1},
    Threading::Tasks::{Task_1, UnwrapPromise_1},
    ValueTuple,
};
use bs_cordl::UnityEngine::UIElements::{BasePopupField_2, PopupField_1};
use layout_tests::check;

#[test]
fn list() {
    macro_rules! check_list {
        ($class:literal, $list:ty) => {
            check(
                $class,
                &[
                    ("size", 0x28, size_of::<$list>()),
                    ("_items", 0x10, offset_of!($list, _items)),
                    ("_size", 0x18, offset_of!($list, _size)),
                    ("_version", 0x1c, offset_of!($list, _version)),
                    ("_syncRoot", 0x20, offset_of!($list, _syncRoot)),
                ],
            )
        };
    }
    check_list!("List<int>", List_1<i32>);
    check_list!("List<bool>", List_1<bool>);
}

#[test]
fn key_value_pair() {
    check(
        "KeyValuePair<int, byte>",
        &[
            ("size", 8, size_of::<KeyValuePair_2<i32, u8>>()),
            ("key", 0, offset_of!(KeyValuePair_2<i32, u8>, key)),
            ("value", 4, offset_of!(KeyValuePair_2<i32, u8>, value)),
        ],
    );
    check(
        "KeyValuePair<byte, long>",
        &[
            ("size", 16, size_of::<KeyValuePair_2<u8, i64>>()),
            ("key", 0, offset_of!(KeyValuePair_2<u8, i64>, key)),
            ("value", 8, offset_of!(KeyValuePair_2<u8, i64>, value)),
        ],
    );
}

/// Checks that `$field` comes right after `$last`, the last field of the
/// parent. IL2CPP puts it there even if that is in the parent's padding.
macro_rules! check_follows {
    ($class:ty, $field:ident: $ty:ty, after $parent:ty, $last:ident: $last_ty:ty) => {
        check(
            stringify!($class),
            &[(
                stringify!($field),
                (offset_of!($parent, $last) + size_of::<$last_ty>())
                    .next_multiple_of(align_of::<$ty>()),
                offset_of!($class, $field),
            )],
        )
    };
}

/// `class UnwrapPromise<T> : Task<T>`, where `Task<T>` ends with a `T`.
#[test]
fn fields_follow_a_type_parameter() {
    macro_rules! check_promise {
        ($($t:ty),*) => {
            $(check_follows!(UnwrapPromise_1<$t>, _state: u8, after Task_1<$t>, m_result: $t);)*
        };
    }
    check_promise!(bool, i16, i32, i64, KeyValuePair_2<i32, u8>, KeyValuePair_2<i64, u8>);
}

/// `class PopupField<T> : BasePopupField<T, T>`, where `BasePopupField` ends
/// with a `bool`, and one of its parents has a `T`.
#[test]
fn fields_follow_a_field_that_a_type_parameter_moves() {
    macro_rules! check_popup {
        ($($t:ty),*) => {
            $(check_follows!(
                PopupField_1<$t>, m_Index: i32,
                after BasePopupField_2<$t, $t>, m_AutoCloseMenu: bool
            );)*
        };
    }
    check_popup!(bool, i32, i64, KeyValuePair_2<i64, i64>);
}

#[test]
fn fields_of_an_open_parent_are_shared() {
    let mut promise: UnwrapPromise_1<i32> = unsafe { zeroed() };
    promise.m_result = -1;
    promise._state = 7;
    promise._lookForOce = true;
    assert_eq!((promise.m_result, promise._state, promise._lookForOce), (-1, 7, true));
    promise.m_result = 0;
    assert_eq!((promise.m_result, promise._state, promise._lookForOce), (0, 7, true));
}

#[test]
fn padded_structs_have_a_default() {
    let _ = ValueTuple::default();
}
