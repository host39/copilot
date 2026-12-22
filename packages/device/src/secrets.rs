//! Where the key of an account stays between two starts of the app.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// The secret store of the system. Its failures only cost the person an unlock.
pub trait SecretStore: Send + Sync {
    fn read(&self, name: &str) -> Option<String>;
    /// Says whether the value stays when the app ends.
    fn write(&self, name: &str, value: &str) -> bool;
    fn delete(&self, name: &str);
}

/// For a system without a secret store: the key is gone when the app ends.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn read(&self, name: &str) -> Option<String> {
        let values = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        values.get(name).cloned()
    }

    fn write(&self, name: &str, value: &str) -> bool {
        let mut values = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        values.insert(name.to_owned(), value.to_owned());
        false
    }

    fn delete(&self, name: &str) {
        let mut values = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        values.remove(name);
    }
}
