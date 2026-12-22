//! The secret store of the system: the Secret Service on Linux (GNOME Keyring, KWallet) and
//! Android's Keystore. It keeps the key of an encrypted account between two starts.

use std::sync::{Arc, mpsc};
use std::thread;

use copilot_device::{MemoryStore, SecretStore};
use keyring_core::api::CredentialStore;
use keyring_core::{Entry, Error, Result};

/// The name that the store shows for the entries of the app.
const SERVICE: &str = "Copilot";

type Work = Box<dyn FnOnce(&mut Option<Arc<CredentialStore>>) + Send>;

/// Without a store of the system, or when it refuses, the key only stays until the app ends.
///
/// The store lives on a thread of its own, from its first use to its end: the Secret Service
/// blocks while it waits for answers, which the threads of the async runtime must not.
pub struct SystemSecrets {
    thread: mpsc::Sender<Work>,
    memory: MemoryStore,
}

fn open() -> Result<Arc<CredentialStore>> {
    #[cfg(target_os = "android")]
    let store = android_native_keyring_store::Store::new()?;
    #[cfg(not(target_os = "android"))]
    let store = zbus_secret_service_keyring_store::Store::new()?;
    Ok(store)
}

impl SystemSecrets {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel::<Work>();
        thread::spawn(move || {
            let mut store = None;
            for work in receiver {
                work(&mut store);
            }
        });
        Self {
            thread: sender,
            memory: MemoryStore::default(),
        }
    }

    fn with<T: Send + 'static>(
        &self,
        name: &str,
        work: impl FnOnce(&Entry) -> Result<T> + Send + 'static,
    ) -> Option<T> {
        let name = name.to_owned();
        let (sender, answer) = mpsc::channel();
        let work: Work = Box::new(move |store| {
            let result = (|| {
                let store = match store {
                    Some(store) => store,
                    None => store.insert(open()?),
                };
                work(&Entry::new_in_store(store, SERVICE, &name)?)
            })();
            // Nobody waits any more when the app ends.
            let _ = sender.send(result);
        });
        self.thread.send(work).ok()?;
        match answer.recv().ok()? {
            Ok(value) => Some(value),
            Err(Error::NoEntry) => None,
            Err(error) => {
                tracing::warn!(error = %error, "native.secrets.failed");
                None
            }
        }
    }
}

impl SecretStore for SystemSecrets {
    fn read(&self, name: &str) -> Option<String> {
        let kept = self.memory.read(name);
        kept.or_else(|| self.with(name, Entry::get_password))
    }

    fn write(&self, name: &str, value: &str) -> bool {
        let is_kept = self.with(name, {
            let value = value.to_owned();
            move |entry| entry.set_password(&value)
        });
        let is_kept = is_kept.is_some();
        if is_kept {
            self.memory.delete(name);
        } else {
            self.memory.write(name, value);
        }
        is_kept
    }

    fn delete(&self, name: &str) {
        self.memory.delete(name);
        self.with(name, Entry::delete_credential);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a session with an unlocked store, see `packages/native/README.md`.
    #[test]
    #[ignore = "requires a Secret Service"]
    fn keeps_secrets_in_the_system() {
        let runtime = tauri::async_runtime::handle();
        runtime.block_on(async {
            let secrets = SystemSecrets::new();
            assert!(secrets.write("test", "a key"));
            // Another start of the app.
            let secrets = SystemSecrets::new();
            assert_eq!(secrets.read("test").as_deref(), Some("a key"));
            secrets.delete("test");
            assert_eq!(secrets.read("test"), None);
        });
    }

    #[test]
    fn works_without_a_store() {
        let secrets = SystemSecrets::new();
        secrets.write("missing store", "a key");
        assert_eq!(secrets.read("missing store").as_deref(), Some("a key"));
        secrets.delete("missing store");
        assert_eq!(secrets.read("missing store"), None);
    }
}
