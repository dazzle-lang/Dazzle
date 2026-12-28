//! What the checker's threads read together, and one of them changes while there is only it.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A `T` that a copy of shares: the bodies of a layer are checked on several threads, each with a
/// [`crate::Ctx`] of its own, and none changes the types. Changing it while another holds it copies
/// it first, so what one thread did no other would see.
#[derive(Clone, Default)]
pub(crate) struct Shared<T>(Arc<T>);

impl<T: Clone> Shared<T> {
    pub fn new(it: T) -> Shared<T> {
        Shared(Arc::new(it))
    }

    pub fn into_inner(self) -> T {
        Arc::unwrap_or_clone(self.0)
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        debug_assert!(Arc::strong_count(&self.0) == 1, "changed while other threads read it");
        Arc::make_mut(&mut self.0)
    }
}
