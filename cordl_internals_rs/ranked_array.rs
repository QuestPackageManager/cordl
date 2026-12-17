use quest_hook::libil2cpp::{
    raw, Il2CppArray, Il2CppClass, Il2CppObject, Il2CppType, Type, WrapRaw,
};

/// A rectangular managed array. Keep its rank in the type for overload
/// resolution without exposing the vector-only constructors of Il2CppArray.
#[repr(transparent)]
pub struct RankedArray<T: Type, const RANK: u32>(Il2CppArray<T>);

impl<T: Type, const RANK: u32> AsRef<Il2CppObject> for RankedArray<T, RANK> {
    fn as_ref(&self) -> &Il2CppObject {
        self.0.as_ref()
    }
}

impl<T: Type, const RANK: u32> AsMut<Il2CppObject> for RankedArray<T, RANK> {
    fn as_mut(&mut self) -> &mut Il2CppObject {
        self.0.as_mut()
    }
}

// SAFETY: IL2CPP uses the same object and array header for vectors and
// rectangular arrays. Only class resolution and the bounds differ.
unsafe impl<T: Type, const RANK: u32> Type for RankedArray<T, RANK> {
    type Held<'a> = Option<&'a mut Self>;
    type HeldRaw = *mut Self;
    const NAMESPACE: &'static str = "System";
    const CLASS_NAME: &'static str = "Array";

    fn class() -> &'static Il2CppClass {
        assert!((2..=255).contains(&RANK));
        unsafe { Il2CppClass::wrap(raw::array_class_get(T::class().raw(), RANK)) }
    }

    fn matches_reference_argument(ty: &Il2CppType) -> bool {
        ty.class().is_assignable_from(Self::class())
    }
    fn matches_reference_parameter(ty: &Il2CppType) -> bool {
        Self::class().is_assignable_from(ty.class())
    }
    fn matches_value_argument(_: &Il2CppType) -> bool {
        false
    }
    fn matches_value_parameter(_: &Il2CppType) -> bool {
        false
    }
}
