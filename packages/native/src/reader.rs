//! The process that reads a document: this program again on Linux, and on Android the program that
//! the APK carries next to the app's library (`apps/apk/scripts/reader.sh`), the only place that
//! Android starts programs from.

use std::io;
use std::process::ExitCode;

use copilot_documents::{ChildReader, READ_DOCUMENT};

/// Reads the document if this process was started for one. `main` calls it before anything else.
pub fn read_document() -> Option<ExitCode> {
    let is_reader = std::env::args_os().nth(1)? == READ_DOCUMENT;
    is_reader.then(copilot_documents::read_document)
}

#[cfg(not(target_os = "android"))]
pub fn reader() -> io::Result<ChildReader> {
    ChildReader::current()
}

#[cfg(target_os = "android")]
pub fn reader() -> io::Result<ChildReader> {
    let maps = std::fs::read_to_string("/proc/self/maps")?;
    let folder = folder(&maps).ok_or_else(|| io::Error::other("the app's library has no file"))?;
    Ok(ChildReader::new(folder.join("libreader.so")))
}

/// The folder of the app's library, from the list of what is loaded.
#[cfg(any(target_os = "android", test))]
fn folder(maps: &str) -> Option<&std::path::Path> {
    let path = maps
        .lines()
        .filter_map(|line| line.find('/').map(|start| &line[start..]))
        .find(|path| path.ends_with("/libcopilot_apk_lib.so"))?;
    std::path::Path::new(path).parent()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn finds_the_folder_of_the_library() {
        let folder_of = "/data/app/~~kP0w==/com.host39.copilot-x1==/lib/arm64";
        let maps = format!(
            "7a1000-7a2000 r--p 00000000 fe:2c 12 /system/lib64/libc.so\n\
             7a3000-7a4000 rw-p 00000000 00:00 0\n\
             7b1000-7b2000 r-xp 00000000 fe:2c 99                  {folder_of}/libcopilot_apk_lib.so\n"
        );
        assert_eq!(folder(&maps), Some(Path::new(folder_of)));
        assert_eq!(folder("7a3000-7a4000 rw-p 00000000 00:00 0"), None);
    }
}
