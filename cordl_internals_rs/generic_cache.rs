use std::any::TypeId;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

// A function-local static is shared by all Rust monomorphizations. Give each
// closed type its own OnceLock, scoped to one generated lookup site.
type Entry<T> = Arc<OnceLock<&'static T>>;
pub(crate) struct GenericCache<T: 'static>(LazyLock<RwLock<HashMap<TypeId, Entry<T>>>>);

impl<T> GenericCache<T> {
    pub(crate) const fn new() -> Self {
        Self(LazyLock::new(RwLock::default))
    }

    pub(crate) fn get<K: 'static>(&self, init: impl FnOnce() -> &'static T) -> &'static T {
        let key = TypeId::of::<K>();
        if let Some(value) = self.0.read().unwrap().get(&key).and_then(|cell| cell.get()) {
            return value;
        }
        // Resolving a class or method can itself require another instantiation.
        // Drop the map lock before entering IL2CPP.
        let cell = self.0.write().unwrap().entry(key).or_default().clone();
        cell.get_or_init(init)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_declaring_type_and_method_arguments() {
        fn lookup<T: 'static, U: 'static>(value: &'static i32) -> &'static i32 {
            static CACHE: GenericCache<i32> = GenericCache::new();
            CACHE.get::<(Vec<T>, U)>(|| value)
        }

        assert_eq!(*lookup::<i32, bool>(&1), 1);
        assert_eq!(*lookup::<f32, bool>(&2), 2);
        assert_eq!(*lookup::<i32, u8>(&3), 3);
        assert_eq!(*lookup::<i32, bool>(&4), 1);
    }

    #[test]
    fn can_initialize_a_different_key_during_lookup() {
        static CACHE: GenericCache<i32> = GenericCache::new();
        assert_eq!(*CACHE.get::<i32>(|| CACHE.get::<f32>(|| &42)), 42);
    }
}
