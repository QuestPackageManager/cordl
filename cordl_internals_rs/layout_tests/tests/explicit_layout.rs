//! The accessors of a struct with an explicit layout, whose fields overlap.

use bs_cordl::UnityEngine::Color32;

#[test]
fn fields_share_their_bytes() {
    let mut color = Color32::default();
    color.set_rgba(0x04030201);
    assert_eq!([color.r(), color.g(), color.b(), color.a()], [1, 2, 3, 4]);
    color.set_g(0xff);
    assert_eq!(color.rgba(), 0x0403ff01);
}
