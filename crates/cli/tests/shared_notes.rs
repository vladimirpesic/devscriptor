//! `devscriptor context share`, `unshare` and `sync`: the notes of a project
//! are on every machine that shares them through the folder, in each of its
//! databases, once its user has said so.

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

    /// The database of the MCP server.
    fn servers(&self) -> PathBuf {
        self.0.join("data/devscriptor/default.db")
    }

    /// `devscriptor <args>` in the project, isolated from the user's data.
    fn command(&self, args: &[&str]) -> Command {
        self.command_on(&self.0.join("index.db"), args)
    }

    fn command_on(&self, database: &Path, args: &[&str]) -> Command {
        let mut command = self.command_on_any(args);
        command.arg("--database").arg(database);
        command
    }

    /// One that is told no database.
    fn command_on_any(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_devscriptor"));
        command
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
        succeeds(&mut self.command(args))
    }

    fn add(&self, title: &str) {
        self.run(&["context", "add", "--title", title, "--content", "Prices"]);
    }

    fn lists(&self, title: &str) -> bool {
        self.run(&["context", "list"]).0.contains(title)
    }
}

fn succeeds(command: &mut Command) -> (String, String) {
    let (is_success, stdout, stderr) = ends(command);
    assert!(is_success, "{command:?}: {stdout}{stderr}");
    (stdout, stderr)
}

/// Whether the command succeeds, and what it prints on stdout and on stderr.
fn ends(command: &mut Command) -> (bool, String, String) {
    let output = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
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
    let (shared, _) = bob.run(&["context", "share", &folder, "--yes"]);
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
        shared.starts_with(&format!("The notes of {} are", project.display())),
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

/// Have the MCP server's database hold the project at `project`.
fn scan(machine: &Machine, project: &Path) {
    std::fs::create_dir_all(machine.servers().parent().unwrap()).unwrap();
    let scan = ["scan", "--skip-embeddings", project.to_str().unwrap()];
    succeeds(&mut machine.command_on(&machine.servers(), &scan));
}

/// The user of a server has no database in the project, and may be anywhere in
/// it.
#[test]
fn no_database_has_to_be_named_or_made() {
    let (_place, ann, bob, folder) = team();
    scan(&ann, &ann.0.join("shop"));
    let by_agent = ["context", "add", "--title", "Cents", "--content", "Prices"];
    succeeds(&mut ann.command_on(&ann.servers(), &by_agent));
    let share = ["context", "share", &folder, "--yes"];
    let (shared, _) = succeeds(
        ann.command_on_any(&share)
            .current_dir(ann.0.join("shop/src")),
    );
    assert!(shared.contains("1 sent"), "{shared}");
    // One made later follows.
    let (shared, _) = succeeds(&mut bob.command_on_any(&share));
    assert!(shared.contains("No database holds notes"), "{shared}");
    assert!(bob.lists("Cents"));
    let (is_success, _, refused) = ends(&mut bob.command_on(Path::new("none.db"), &share));
    assert!(
        !is_success && refused.contains("no database at none.db"),
        "{refused}"
    );
}

#[test]
fn one_command_covers_the_servers_database() {
    let (place, ann, bob, folder) = team();
    ann.add("By hand");
    let by_agent = [
        "context",
        "add",
        "--title",
        "By an agent",
        "--content",
        "Prices",
    ];
    scan(&ann, &ann.0.join("shop"));
    succeeds(&mut ann.command_on(&ann.servers(), &by_agent));
    // The server of another project has no part in it.
    scan(&bob, &place.path().join("ann"));

    let (shared, _) = ann.run(&["context", "share", &folder]);
    assert_eq!(shared.matches("1 sent").count(), 2, "{shared}");
    let (shared, _) = bob.run(&["context", "share", &folder, "--yes"]);
    assert_eq!(shared.matches("0 sent").count(), 1, "{shared}");
    assert!(bob.lists("By hand") && bob.lists("By an agent"));

    let (ended, _) = ann.run(&["context", "unshare"]);
    assert_eq!(ended.matches("no longer shared").count(), 1, "{ended}");
    succeeds(&mut ann.command_on(&ann.servers(), &by_agent));
    let (synced, _) = bob.run(&["context", "sync"]);
    assert!(synced.contains("nothing new"), "{synced}");
}

#[test]
fn the_index_of_another_version_is_left_to_it() {
    let (_place, ann, _, folder) = team();
    scan(&ann, &ann.0.join("shop"));
    let servers = rusqlite::Connection::open(ann.servers()).unwrap();
    servers
        .execute_batch("UPDATE metadata SET value = '1' WHERE key = 'schema_version'")
        .unwrap();
    let (_, warned) = ann.run(&["context", "share", &folder]);
    assert!(warned.contains("another version"), "{warned}");
    let entities: i64 = servers
        .query_row("SELECT COUNT(*) FROM entities", [], |row| row.get(0))
        .unwrap();
    assert!(entities > 0);
}

#[test]
fn notes_that_come_with_a_repository_are_used_once_they_are_approved() {
    let (_place, ann, bob, _) = team();
    ann.add("Cents\u{1b}[2K");
    let (shared, _) = ann.run(&["context", "share"]);
    let folder = Path::new("shop").join(".devscriptor").join("notes");
    let own = dunce::canonicalize(ann.0.join(&folder)).unwrap();
    assert!(shared.contains(&*own.to_string_lossy()), "{shared}");
    // As `git clone` does.
    copy_directory(&own, &bob.0.join(&folder));

    let (listed, noted) = bob.run(&["context", "list"]);
    assert!(!listed.contains("Cents"), "{listed}");
    assert!(noted.contains("are not used"), "{noted}");
    let (shown, _) = bob.run(&["context", "share", "--dry-run"]);
    assert!(
        shown.contains("[general] Cents\\u{1b}[2K (by agent)\nPrices"),
        "{shown}"
    );
    // With nobody to ask, they stay unused.
    let (is_success, asked, refused) = ends(&mut bob.command(&["context", "share"]));
    assert!(!is_success);
    assert!(
        asked.contains("[general] Cents") && !asked.contains("Prices"),
        "{asked}"
    );
    assert!(refused.contains("--yes"), "{refused}");
    assert!(!bob.lists("Cents"));

    bob.run(&["context", "share", "--yes"]);
    let (listed, noted) = bob.run(&["context", "list"]);
    assert!(listed.contains("Cents"), "{listed}");
    assert_eq!(noted, "");
    // It is asked once.
    bob.run(&["context", "share"]);
}

fn copy_directory(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            copy_directory(&from, &to);
        } else {
            std::fs::copy(from, to).unwrap();
        }
    }
}
