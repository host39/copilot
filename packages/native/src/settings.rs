//! Settings of this device: a JSON file in the app's configuration folder that only its owner
//! reads.

use std::io::{self, ErrorKind, Write};
use std::marker::PhantomData;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct SettingsFile<T> {
    file: PathBuf,
    content: PhantomData<T>,
}

impl<T: Default + DeserializeOwned + Serialize> SettingsFile<T> {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            content: PhantomData,
        }
    }

    /// The defaults when there is no file yet.
    pub fn read(&self) -> io::Result<T> {
        match std::fs::read(&self.file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(T::default()),
            Err(error) => Err(error),
        }
    }

    /// Replaces the file as a whole, so a crash never leaves half of it.
    pub fn write(&self, content: &T) -> io::Result<()> {
        if let Some(folder) = self.file.parent() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        let next = self.file.with_extension("json.new");
        // A leftover of a crash may have other permissions.
        match std::fs::remove_file(&next) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&next)?;
        file.write_all(&serde_json::to_vec_pretty(content)?)?;
        file.sync_all()?;
        std::fs::rename(&next, &self.file)
    }
}
