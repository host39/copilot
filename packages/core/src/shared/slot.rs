//! A setting that can change while the services that use it run.

use std::sync::{Arc, PoisonError, RwLock};

/// Holds a value or nothing. Work that has started goes on with what it got.
#[derive(Debug)]
pub struct Slot<T>(RwLock<Option<Arc<T>>>);

impl<T> Slot<T> {
    pub fn new(value: Option<T>) -> Self {
        Self(RwLock::new(value.map(Arc::new)))
    }

    pub fn get(&self) -> Option<Arc<T>> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, value: Option<T>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = value.map(Arc::new);
    }
}
