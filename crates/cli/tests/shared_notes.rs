//! `devscriptor context share`, `unshare` and `sync`: the notes of a project
//! are on every machine that shares them through the folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::TempDir;

/// A machine: a checkout of the project, scanned, and its database.
struct Machine(PathBuf);

impl Machine {
    fn new(place: &Path, name: &str) -> Self {
        let machine = Self(place.join(name));
        let source = machine.0.join("shop/src");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("cart.py"), "def total():\n    return 1\n").unwrap();
        machine.run(&["scan", "--skip-embeddings", "."]);
        machine
    }

    /// `devscriptor <args>` in the project, isolated from the user's data.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_devscriptor"));
        command
            .arg("--database")
            .arg(self.0.join("index.db"))
            .args(args)
            .current_dir(self.0.join("shop"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .stdin(Stdio::null());
        command
    }

    /// What `devscriptor <args>` prints on stdout and on stderr.
    fn run(&self, args: &[&str]) -> (String, String) {
        let output = self.command(args).output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        let (stdout, stderr) = (text(output.stdout), text(output.stderr));
        assert!(output.status.success(), "{args:?}: {stdout}{stderr}");
        (stdout, stderr)
    }

    fn add(&self, title: &str) {
        self.run(&["context", "add", "--title", title, "--content", "Prices"]);
    }

    fn lists(&self, title: &str) -> bool {
        self.run(&["context", "list"]).0.contains(title)
    }
}

fn team() -> (TempDir, Machine, Machine, String) {
    let place = TempDir::new().unwrap();
    let (ann, bob) = (
        Machine::new(place.path(), "ann"),
        Machine::new(place.path(), "bob"),
    );
    let folder = place.path().join("shared").to_string_lossy().into_owned();
    (place, ann, bob, folder)
}

#[test]
fn a_note_added_on_one_machine_is_listed_on_the_other() {
    let (_place, ann, bob, folder) = team();
    ann.add("Cents");
    let (shared, _) = ann.run(&["context", "share", &folder]);
    assert!(shared.contains("1 sent"), "{shared}");
    let (shared, _) = bob.run(&["context", "share", &folder]);
    assert!(shared.contains("1 new"), "{shared}");
    assert!(bob.lists("Cents"));

    // Every command exchanges them.
    bob.add("Euros");
    assert!(ann.lists("Euros"));
    let (note, _) = ann.run(&["context", "search", "Euros"]);
    let id = note
        .split('#')
        .nth(1)
        .and_then(|rest| rest.split(' ').next());
    ann.run(&["context", "delete", id.unwrap()]);
    let (synced, _) = bob.run(&["context", "sync"]);
    assert!(synced.contains("1 deleted"), "{synced}");
    assert!(!bob.lists("Euros"));

    // One that no longer shares keeps what it has.
    let (ended, _) = bob.run(&["context", "unshare"]);
    assert!(ended.contains("no longer shared"), "{ended}");
    ann.add("Later");
    assert!(bob.lists("Cents") && !bob.lists("Later"));
    let (synced, _) = bob.run(&["context", "sync"]);
    assert!(synced.contains("No notes are shared"), "{synced}");
}

#[test]
fn the_project_is_the_scanned_one_that_holds_the_directory() {
    let (place, ann, _, folder) = team();
    let output = ann
        .command(&["context", "share", &folder])
        .current_dir(ann.0.join("shop/src"))
        .output()
        .unwrap();
    let shared = String::from_utf8(output.stdout).unwrap();
    let project = dunce::canonicalize(place.path())
        .unwrap()
        .join("ann")
        .join("shop");
    assert!(
        shared.starts_with(&format!("The notes of {} in", project.display())),
        "{shared}"
    );
}

#[test]
fn a_folder_that_is_away_is_a_warning_and_the_sync_command_fails() {
    let (place, ann, _, folder) = team();
    ann.run(&["context", "share", &folder]);
    std::fs::rename(&folder, place.path().join("away")).unwrap();
    ann.add("Cents");
    let (listed, warned) = ann.run(&["context", "list"]);
    assert!(listed.contains("Cents"), "{listed}");
    assert!(warned.contains("Warning: notes shared through"), "{warned}");
    let output = ann.command(&["context", "sync"]).output().unwrap();
    assert!(!output.status.success());
}

#[test]
fn a_folder_that_holds_other_files_is_refused() {
    let (place, ann, _, _) = team();
    let used = place.path().join("used");
    std::fs::create_dir(&used).unwrap();
    std::fs::write(used.join("photo.jpg"), "").unwrap();
    let output = ann
        .command(&["context", "share", used.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("holds other files"), "{stderr}");
    assert_eq!(std::fs::read_dir(&used).unwrap().count(), 1);
}
