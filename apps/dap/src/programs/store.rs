//! The saved programs: one JSON file in the app's configuration folder, readable by its owner
//! only, since a program's variables may hold an API key.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The server's limits for a program on its own host (`STDIO_*` in core's constants).
const ARGS_MAX: usize = 64;
const TEXT_MAX_CHARS: usize = 8_192;

/// Programs by tool server id.
pub type Programs = BTreeMap<String, Program>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Program {
    /// The Copilot server it was added on; no other server's chats reach it.
    pub origin: String,
    /// A path, or a name looked up in `PATH`.
    pub command: String,
    pub args: Vec<String>,
    /// Added to the environment the app runs in.
    pub env: BTreeMap<String, String>,
}

impl Program {
    /// Refuses what no program can be started with, or what a dialog could not show.
    pub fn check(&self) -> Result<(), String> {
        let fits = |text: &str| !text.contains('\0') && text.chars().count() <= TEXT_MAX_CHARS;
        if self.command.is_empty() || self.command.chars().any(char::is_control) {
            return Err("Enter the program's name or path, on one line.".to_owned());
        }
        if self.args.len() > ARGS_MAX {
            return Err(format!("A program takes at most {ARGS_MAX} arguments."));
        }
        let names = self
            .env
            .keys()
            .all(|name| !name.is_empty() && !name.contains(['=', '\0', '\n']));
        let texts = self.args.iter().chain(self.env.values());
        if !names || !fits(&self.command) || !texts.into_iter().all(|text| fits(text)) {
            return Err("An argument or variable of the program is not valid.".to_owned());
        }
        Ok(())
    }

    /// The command as a shell would need it written; the program runs without one.
    pub fn line(&self) -> String {
        std::iter::once(&self.command)
            .chain(&self.args)
            .map(|word| quote(word))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn quote(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

pub struct Store {
    file: PathBuf,
}

impl Store {
    pub fn new(file: PathBuf) -> Self {
        Self { file }
    }

    /// Every saved program; none when there is no file yet.
    pub fn read(&self) -> io::Result<Programs> {
        match std::fs::read(&self.file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Programs::new()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, server_id: String, program: Program) -> io::Result<()> {
        let mut programs = self.read()?;
        programs.insert(server_id, program);
        self.write(&programs)
    }

    pub fn remove(&self, server_id: &str) -> io::Result<()> {
        let mut programs = self.read()?;
        if programs.remove(server_id).is_some() {
            self.write(&programs)?;
        }
        Ok(())
    }

    /// Replaces the file as a whole, so a crash never leaves half of it.
    fn write(&self, programs: &Programs) -> io::Result<()> {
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
        file.write_all(&serde_json::to_vec_pretty(programs)?)?;
        file.sync_all()?;
        std::fs::rename(&next, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn program(command: &str) -> Program {
        Program {
            origin: "https://copilot.example.com".to_owned(),
            command: command.to_owned(),
            args: vec!["--root".to_owned(), "/home/me/My Files".to_owned()],
            env: BTreeMap::from([("KEY".to_owned(), "value".to_owned())]),
        }
    }

    #[test]
    fn keeps_programs_in_a_file_only_its_owner_reads() {
        let folder = std::env::temp_dir().join(format!("copilot-programs-{}", std::process::id()));
        let file = folder.join("app").join("programs.json");
        let store = Store::new(file.clone());
        assert!(store.read().unwrap().is_empty());
        store.save("a".to_owned(), program("npx")).unwrap();
        store.save("b".to_owned(), program("uvx")).unwrap();
        store.save("a".to_owned(), program("node")).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        store.remove("b").unwrap();
        store.remove("missing").unwrap();
        let programs = Store::new(file).read().unwrap();
        assert_eq!(
            programs,
            Programs::from([("a".to_owned(), program("node"))])
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn refuses_a_program_that_cannot_start() {
        assert!(program("npx").check().is_ok());
        assert!(program("").check().is_err());
        assert!(program("npx\nrm").check().is_err());
        let mut many = program("npx");
        many.args = vec![String::new(); ARGS_MAX + 1];
        assert!(many.check().is_err());
        let mut variable = program("npx");
        variable.env.insert("A=B".to_owned(), String::new());
        assert!(variable.check().is_err());
        let mut nul = program("npx");
        nul.args = vec!["a\0b".to_owned()];
        assert!(nul.check().is_err());
    }

    #[test]
    fn writes_the_command_unambiguously() {
        assert_eq!(program("npx").line(), "npx --root '/home/me/My Files'");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("it's"), "'it'\\''s'");
    }
}
