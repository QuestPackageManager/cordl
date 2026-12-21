//! `class PopupField<T> : BasePopupField<T, T>`, where `BasePopupField` ends
//! with a `bool`, and one of its parents has a `T` that moves it.

use bs_cordl::System::Collections::Generic::KeyValuePair_2;
use bs_cordl::UnityEngine::UIElements::{BasePopupField_2, PopupField_1};
use layout_tests::check_follows;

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
