//! `class UnwrapPromise<T> : Task<T>`, where `Task<T>` ends with a `T`, so its
//! end is different for each type.

use std::mem::zeroed;

use bs_cordl::System::{
    Collections::Generic::KeyValuePair_2,
    Threading::Tasks::{Task_1, UnwrapPromise_1},
};
use layout_tests::check_follows;

#[test]
fn fields_follow_a_type_parameter() {
    macro_rules! check_promise {
        ($($t:ty),*) => {
            $(check_follows!(UnwrapPromise_1<$t>, _state: u8, after Task_1<$t>, m_result: $t);)*
        };
    }
    check_promise!(bool, i16, i32, i64, KeyValuePair_2<i32, u8>, KeyValuePair_2<i64, u8>);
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
