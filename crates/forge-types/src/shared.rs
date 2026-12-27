use crate::RecoverRwLock;
use std::fmt;
use std::sync::{Arc, RwLock};

pub struct Shared<T>(Arc<RwLock<Arc<T>>>);

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Shared").field(&self.load()).finish()
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(RwLock::new(Arc::new(value))))
    }

    pub fn load(&self) -> Arc<T> {
        Arc::clone(&self.0.read_recover())
    }

    pub fn store(&self, value: T) {
        self.store_arc(Arc::new(value));
    }

    pub fn store_arc(&self, value: Arc<T>) {
        let mut guard = self.0.write_recover();
        *guard = value;
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_is_frozen_after_store() {
        let shared = Shared::new(vec![1, 2, 3]);
        let snapshot = shared.load();

        shared.store(vec![9, 9]);

        assert_eq!(*snapshot, vec![1, 2, 3]);
    }

    #[test]
    fn load_after_store_sees_new_value() {
        let shared = Shared::new(vec![1, 2, 3]);

        shared.store(vec![9, 9]);

        assert_eq!(*shared.load(), vec![9, 9]);
    }

    #[test]
    fn store_arc_keeps_callers_arc_identity() {
        let shared = Shared::new(0u32);
        let arc = Arc::new(42u32);

        shared.store_arc(Arc::clone(&arc));

        assert!(Arc::ptr_eq(&shared.load(), &arc));
    }

    #[test]
    fn clone_sees_store_through_original() {
        let original = Shared::new(1u32);
        let clone = original.clone();
        let published = Arc::new(7u32);

        original.store_arc(Arc::clone(&published));

        assert!(Arc::ptr_eq(&clone.load(), &published));
    }
}
