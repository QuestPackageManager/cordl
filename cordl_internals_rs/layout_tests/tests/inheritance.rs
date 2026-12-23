//! Uses inherited fields through `Deref`, as mods do, on a chain of classes
//! that each start in the padding of their parent,
//! except on Windows: `Image: MaskableGraphic: Graphic`.

use std::mem::{MaybeUninit, offset_of};
use std::ptr::from_ref;

use bs_cordl::UnityEngine::UI::{Graphic, Image, MaskableGraphic};
use libil2cpp::{Gc, GcTracked, Type, UnityObject};

fn zeroed_image() -> Image {
    // Null references, zero numbers and `false` are valid for every field.
    unsafe { MaybeUninit::zeroed().assume_init() }
}

#[test]
fn parents_start_at_the_object() {
    let image = zeroed_image();
    let maskable: &MaskableGraphic = &image;
    let graphic: &Graphic = maskable;
    assert_eq!(from_ref(maskable).addr(), from_ref(&image).addr());
    assert_eq!(from_ref(graphic).addr(), from_ref(&image).addr());
}

#[test]
fn inherited_fields_have_their_offset_in_the_object() {
    let image = zeroed_image();
    let start = from_ref(&image).addr();
    let offset = |field: usize| field - start;
    // The last field of `Graphic`, then the first of `MaskableGraphic`.
    let last = from_ref(&image._useLegacyMeshGeneration_k__BackingField);
    let first = from_ref(&image.m_ShouldRecalculateStencil);
    assert_eq!(
        offset(last.addr()),
        offset_of!(Graphic, _useLegacyMeshGeneration_k__BackingField)
    );
    assert_eq!(offset(first.addr()), offset_of!(MaskableGraphic, m_ShouldRecalculateStencil));
}

#[test]
fn writes_do_not_overlap() {
    let mut image = zeroed_image();
    image._useLegacyMeshGeneration_k__BackingField = true;
    assert!(!image.m_ShouldRecalculateStencil);

    image.m_ShouldRecalculateStencil = true;
    image.m_StencilValue = 7;
    image.m_FillAmount = 0.5;
    image.m_RaycastTarget = true;

    // Through a `&mut` to a parent, whose padding holds a field of the child.
    let graphic: &mut Graphic = &mut image;
    graphic._useLegacyMeshGeneration_k__BackingField = false;

    assert!(!image._useLegacyMeshGeneration_k__BackingField);
    assert!(image.m_ShouldRecalculateStencil);
    assert_eq!(image.m_StencilValue, 7);
    assert_eq!(image.m_FillAmount, 0.5);
    assert!(image.m_RaycastTarget);
    assert!(!image.m_SkipLayoutUpdate);
}

#[test]
fn unity_objects_are_marked() {
    fn null_is_not_awake<T: UnityObject>() {
        // Without this, calls on a boxed struct would pass its header as the value.
        assert!(<T as Type>::HAS_HEADER);
        assert!(!Gc::<T>::null().is_awake());
    }
    null_is_not_awake::<bs_cordl::UnityEngine::Object>();
    null_is_not_awake::<Graphic>();
    null_is_not_awake::<Image>();
}
