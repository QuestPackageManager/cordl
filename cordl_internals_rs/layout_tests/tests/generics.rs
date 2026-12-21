//! Layouts of generic types. The game binary has no table for these, so the
//! numbers are written by hand from the C# declarations.

use std::mem::{offset_of, size_of};

use bs_cordl::System::{
    Collections::Generic::{KeyValuePair_2, List_1},
    ValueTuple,
};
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

#[test]
fn padded_structs_have_a_default() {
    let _ = ValueTuple::default();
}
