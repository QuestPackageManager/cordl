//! The names and values of enum constants, with the `enum_names` feature.

use bs_cordl::{System::DayOfWeek, UnityEngine::KeyCode};

#[test]
fn values_are_in_order() {
    let names: Vec<_> = DayOfWeek::values().map(|day| day.name()).collect();
    assert_eq!(
        names,
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]
    );
    assert_eq!(DayOfWeek::values().len(), 7);
    // C# starts at 0 too, not at the first name in the alphabet.
    assert_eq!(DayOfWeek::default(), DayOfWeek::Sunday);
}

#[test]
fn names_and_values_convert_back() {
    for key in KeyCode::values() {
        assert_eq!(KeyCode::from_name(key.name()), Some(key));
    }
    assert_eq!("Friday".parse(), Ok(DayOfWeek::Friday));
    assert_eq!(format!("{:>7}", DayOfWeek::Friday), " Friday");
    assert_eq!(DayOfWeek::from_value(5), Some(DayOfWeek::Friday));
    assert_eq!(DayOfWeek::from_value(7), None);
    let error = "Someday".parse::<DayOfWeek>().unwrap_err();
    assert_eq!(error.to_string(), "DayOfWeek has no constant \"Someday\"");
}

#[test]
fn constants_can_share_a_value() {
    assert_eq!(KeyCode::LeftApple, KeyCode::LeftCommand);
    assert_eq!(KeyCode::from_name("LeftApple"), KeyCode::from_name("LeftCommand"));
    assert!(KeyCode::from_name("LeftApple").is_some());
}
