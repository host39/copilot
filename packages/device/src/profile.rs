//! What the app remembers between starts, besides secrets.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// The address of the server, without a slash at the end of its path.
    pub server: Option<Url>,
}

/// A file with one value, which is the default as long as there is no file.
pub struct JsonFile<T> {
    path: PathBuf,
    value: PhantomData<fn() -> T>,
}

impl<T: Default + DeserializeOwned + Serialize> JsonFile<T> {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            value: PhantomData,
        }
    }

    pub fn read(&self) -> io::Result<T> {
        match fs::read(&self.path) {
            Ok(content) => serde_json::from_slice(&content)
                .map_err(|error| io::Error::new(ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(T::default()),
            Err(error) => Err(error),
        }
    }

    /// Replaces the file as a whole, so a crash leaves the old one or the new one.
    pub fn write(&self, value: &T) -> io::Result<()> {
        let part = self.path.with_extension("part");
        let mut file = File::create(&part)?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.sync_all()?;
        fs::rename(part, &self.path)
    }
}

/// Makes the folder, which nobody else may read.
pub fn private_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
