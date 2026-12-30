//! Notes shared through a folder: every index that takes part ends with the same
//! notes, whatever each changed meanwhile and in whatever order they meet, and
//! no index is left with fewer because of a file, a database or a process that
//! went missing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devscriptor_core::context_graph::{
    ConceptLinkSpec, ContextConfig, ContextGraphManager, ContextNote, EntityLinkSpec, NoteSharing,
    NoteType, ShareList, Synced, copies_of, notes_in, repository_folder,
};
use devscriptor_core::database::{Database, DatabaseConfig};
use tempfile::TempDir;

/// A machine: an index, a checkout of the project and the user's list of what
/// is shared, beside the index.
struct Machine {
    manager: ContextGraphManager,
    list: ShareList,
    database: PathBuf,
    project: PathBuf,
}

impl Machine {
    /// One whose files are in `name` of `place`.
    fn new(place: &TempDir, name: &str) -> Self {
        let home = place.path().join(name);
        std::fs::create_dir_all(home.join("shop/src")).unwrap();
        std::fs::write(home.join("shop/src/cart.rs"), "fn total() {}\n").unwrap();
        Self::at(&home.join("index.db"), &home.join("shop"))
    }

    fn at(database: &Path, project: &Path) -> Self {
        let project = dunce::canonicalize(project).unwrap();
        let opened = Database::new(DatabaseConfig {
            path: database.to_string_lossy().to_string(),
            ..DatabaseConfig::default()
        })
        .unwrap();
        let list = ShareList::at(list_beside(database));
        Self {
            manager: ContextGraphManager::new(Arc::new(opened), ContextConfig::default())
                .in_workspace(Some(&project))
                .sharing_as(Some(list.clone())),
            list,
            database: database.to_path_buf(),
            project,
        }
    }

    /// The same as it is now, on a machine of its own: with the copy of the
    /// shared notes, or without.
    async fn duplicate(&self, place: &TempDir, name: &str, with_copy: bool) -> Self {
        let home = place.path().join(name);
        std::fs::create_dir_all(&home).unwrap();
        let database = home.join("index.db");
        self.sql("PRAGMA wal_checkpoint(TRUNCATE)");
        std::fs::copy(&self.database, &database).unwrap();
        if list_beside(&self.database).exists() {
            std::fs::copy(list_beside(&self.database), list_beside(&database)).unwrap();
        }
        if with_copy {
            for copy in copies_of(&self.database) {
                let name = copy.file_name().unwrap().to_string_lossy().into_owned();
                std::fs::copy(&copy, home.join(name)).unwrap();
            }
        }
        Self::at(&database, &self.project)
    }

    fn sharing(&self) -> &NoteSharing {
        self.manager.sharing()
    }

    fn share(&self, folder: &Path) {
        self.list.share(folder, &self.project).unwrap();
    }

    async fn sync(&self) -> Synced {
        let mut synced = self.sharing().sync().await.unwrap();
        assert_eq!(synced.len(), 1);
        synced.pop().unwrap().1.unwrap()
    }

    async fn add(&self, title: &str) -> i64 {
        let note = ContextNote::new(NoteType::Adr, title, format!("About {title}."));
        self.manager
            .add_note(note, None, None)
            .await
            .unwrap()
            .note_id
    }

    fn connection(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(&self.database).unwrap();
        conn.busy_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        conn
    }

    fn sql(&self, sql: &str) {
        self.connection().execute_batch(sql).unwrap();
    }

    /// Set `column` of the note titled `title`, as an edit does.
    fn edit(&self, title: &str, column: &str, value: &str) {
        let changed = self
            .connection()
            .execute(
                &format!(
                    "UPDATE context_notes SET {column} = ?1, updated_at = CURRENT_TIMESTAMP \
                     WHERE title = ?2"
                ),
                [value, title],
            )
            .unwrap();
        assert_eq!(changed, 1, "{title}");
    }

    fn delete(&self, title: &str) {
        self.connection()
            .execute("DELETE FROM context_notes WHERE title = ?1", [title])
            .unwrap();
    }

    /// Its notes: title, content and status, with the names they link.
    fn notes(&self) -> BTreeMap<String, String> {
        self.connection()
            .prepare(
                "SELECT title, content || '|' || status || '|' || priority || '|' || \
                 COALESCE((SELECT group_concat(entity_name, ',') FROM \
                    (SELECT entity_name FROM context_entity_links WHERE context_note_id = n.id \
                     ORDER BY entity_name)), '') || '|' || \
                 COALESCE((SELECT group_concat(concept_name, ',') FROM \
                    (SELECT concept_name FROM context_concept_links WHERE context_note_id = n.id \
                     ORDER BY concept_name)), '') \
                 FROM context_notes n",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn titles(&self) -> Vec<String> {
        self.notes().into_keys().collect()
    }
}

fn list_beside(database: &Path) -> PathBuf {
    database.with_file_name("shared-notes.json")
}

/// Machines that share the notes of the project through one folder.
struct Team {
    place: TempDir,
    folder: PathBuf,
    machines: Vec<Machine>,
}

fn team(names: &[&str]) -> Team {
    let place = TempDir::new().unwrap();
    let folder = place.path().join("shared");
    let mut machines = Vec::new();
    for name in names {
        let machine = Machine::new(&place, name);
        machine.share(&folder);
        machines.push(machine);
    }
    Team {
        place,
        folder,
        machines,
    }
}

impl Team {
    /// Every machine reads what every other wrote.
    async fn settle(&self) {
        for _ in 0..2 {
            for machine in &self.machines {
                let synced = machine.sync().await;
                assert_eq!(synced.problems, [] as [&str; 0]);
            }
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for site in std::fs::read_dir(&self.folder).unwrap().flatten() {
            if site.path().is_dir() {
                for file in std::fs::read_dir(site.path()).unwrap() {
                    files.push(file.unwrap().path());
                }
            }
        }
        files.sort();
        files
    }

    /// Whether some file in the folder has `text` in it.
    fn says(&self, text: &str) -> bool {
        self.files().iter().any(|file| {
            std::fs::read(file)
                .unwrap()
                .windows(text.len())
                .any(|bytes| bytes == text.as_bytes())
        })
    }
}

#[tokio::test]
async fn a_note_arrives_with_its_links() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    let file = |machine: &Machine| {
        let file = machine.project.join("src").join("cart.rs");
        file.to_string_lossy().into_owned()
    };
    ann.manager
        .add_note(
            ContextNote::new(NoteType::Adr, "Cents", "Money is in cents."),
            Some(vec![EntityLinkSpec {
                entity_name: Some("total".into()),
                file_path: Some(file(ann)),
                ..EntityLinkSpec::new("function")
            }]),
            Some(vec![ConceptLinkSpec {
                concept_type: "module".into(),
                concept_name: "cart".into(),
                concept_path: Some("src/cart.rs".into()),
                link_type: "references".into(),
            }]),
        )
        .await
        .unwrap();
    assert_eq!(ann.sync().await.sent, 1);
    let synced = bob.sync().await;
    assert_eq!((synced.added, synced.sent), (1, 0));
    assert_eq!(ann.notes(), bob.notes());

    // The path is this machine's, so the note is found by it.
    let found = bob
        .manager
        .get_context_for_entity_filtered("function", Some("total"), Some(&file(bob)))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].note.title, "Cents");
    // And by its words, as one written here.
    assert_eq!(bob.manager.search_notes("cents", 5).await.unwrap().len(), 1);

    // Nothing changed: nothing is written, here or there.
    let files = team.files();
    for machine in [bob, ann, bob] {
        assert_eq!(machine.sync().await, Synced::default());
    }
    assert_eq!(team.files(), files);
}

#[tokio::test]
async fn changes_made_apart_all_hold() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    for title in ["Edited", "Deleted", "Both"] {
        ann.add(title).await;
    }
    team.settle().await;
    ann.edit("Edited", "content", "New text.");
    bob.edit("Edited", "status", "archived");
    ann.delete("Deleted");
    // A change of a note that another deletes goes with it.
    ann.edit("Both", "priority", "9");
    bob.delete("Both");
    bob.add("Added").await;
    team.settle().await;
    assert_eq!(ann.notes(), bob.notes());
    let notes = ann.notes();
    assert_eq!(ann.titles(), ["Added", "Edited"]);
    assert_eq!(notes["Edited"], "New text.|archived|5||");
}

#[tokio::test]
async fn notes_of_other_projects_stay() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    let other = team.place.path().join("ann/diary");
    std::fs::create_dir(&other).unwrap();
    let diary = Machine::at(&ann.database, &other);
    diary.add("Private").await;
    ann.add("Common").await;
    ann.sql(
        "INSERT INTO context_notes (note_type, title, content) VALUES ('general', 'Whose?', '')",
    );
    team.settle().await;
    assert_eq!(bob.titles(), ["Common"]);
    assert_eq!(ann.titles(), ["Common", "Private", "Whose?"]);
    assert!(!team.says("Private") && team.says("Common"));
}

#[tokio::test]
async fn notes_that_do_not_say_their_project_are_shared_when_it_is_clear() {
    let place = TempDir::new().unwrap();
    let ann = Machine::new(&place, "ann");
    let folder = place.path().join("shared");
    let old = |title: &str, file: Option<&Path>| {
        ann.sql(&format!(
            "INSERT INTO context_notes (note_type, title, content) VALUES ('adr', '{title}', 'x')"
        ));
        if let Some(file) = file {
            ann.sql(&format!(
                "INSERT INTO context_entity_links (context_note_id, entity_type, file_path) \
                 SELECT id, 'function', '{}' FROM context_notes WHERE title = '{title}'",
                file.display()
            ));
        }
    };
    old("Linked", Some(&ann.project.join("src/cart.rs")));
    old("Elsewhere", Some(Path::new("/other/src/cart.rs")));
    old("Unlinked", None);
    let shared = || {
        let titles = "SELECT group_concat(title) FROM \
                      (SELECT title FROM context_notes WHERE project IS NOT NULL ORDER BY title)";
        ann.connection()
            .query_row(titles, [], |row| row.get::<_, Option<String>>(0))
            .unwrap()
            .unwrap_or_default()
    };
    // With another project in the index, only a link tells.
    ann.sql(&format!(
        "INSERT INTO metadata (key, value, updated_at) VALUES ('indexed_roots', '[\"/other\", \
         {:?}]', '')",
        ann.project.to_string_lossy()
    ));
    ann.share(&folder);
    let left = ann.sharing().claim(&ann.project, false).await.unwrap();
    assert_eq!((left, shared().as_str()), (Some(2), "Linked"));
    // Without, all are this one's; and when they are said to be.
    let left = ann.sharing().claim(&ann.project, true).await.unwrap();
    assert_eq!(
        (left, shared().as_str()),
        (Some(0), "Elsewhere,Linked,Unlinked")
    );

    let bob = Machine::new(&place, "bob");
    bob.sql(&format!(
        "INSERT INTO context_notes (note_type, title, content) VALUES ('adr', 'Old', 'x');
         INSERT INTO metadata (key, value, updated_at) VALUES ('indexed_roots', '[{:?}]', '')",
        bob.project.to_string_lossy()
    ));
    bob.share(&folder);
    ann.sync().await;
    bob.sync().await;
    assert_eq!(bob.titles(), ["Elsewhere", "Linked", "Old", "Unlinked"]);
}

#[tokio::test]
async fn a_link_by_an_id_names_what_it_links() {
    let team = team(&["ann"]);
    let ann = &team.machines[0];
    ann.sql("INSERT INTO files VALUES ('f-1', '/shop/a.rs', 'rust', 0, 0, '', '', '', '')");
    ann.sql(
        "INSERT INTO entities (id, type, name, file_path, body, start_line, end_line, \
         start_column, end_column, language, created_at, updated_at) \
         VALUES ('e-1', 'function', 'total', '/shop/a.rs', '', 1, 1, 0, 0, 'rust', '', '')",
    );
    let by_id = EntityLinkSpec::new("function").with_entity_id("e-1");
    ann.manager
        .add_note(
            ContextNote::new(NoteType::Adr, "Cents", "x"),
            Some(vec![by_id]),
            None,
        )
        .await
        .unwrap();
    let found = ann
        .manager
        .get_context_for_entity_filtered("function", Some("total"), Some("shop/a.rs"))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
}

#[tokio::test]
async fn the_same_note_on_two_machines_is_one() {
    let place = TempDir::new().unwrap();
    let ann = Machine::new(&place, "ann");
    ann.add("Old").await;
    ann.add("Older").await;
    // The index was copied before its notes were shared.
    let bob = ann.duplicate(&place, "bob", false).await;
    bob.add("Bob's").await;
    let folder = place.path().join("shared");
    for machine in [&ann, &bob, &ann] {
        machine.share(&folder);
        machine.sync().await;
    }
    assert_eq!(ann.titles(), ["Bob's", "Old", "Older"]);
    assert_eq!(ann.notes(), bob.notes());
    let count: i64 = ann
        .connection()
        .query_row("SELECT COUNT(*) FROM context_notes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 3);
}

#[tokio::test]
async fn a_restored_index_deletes_nothing() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    ann.add("First").await;
    team.settle().await;
    let backup = ann.duplicate(&team.place, "backup", false).await;
    let whole_backup = ann.duplicate(&team.place, "whole backup", true).await;
    let empty = {
        let home = team.place.path().join("empty");
        std::fs::create_dir(&home).unwrap();
        Machine::at(&home.join("index.db"), &ann.project)
    };
    ann.add("Second").await;
    bob.add("Third").await;
    team.settle().await;
    ann.delete("First");
    team.settle().await;
    assert_eq!(bob.titles(), ["Second", "Third"]);

    // What the backup lacks was not deleted there; what was deleted since is.
    backup.sync().await;
    assert_eq!(backup.notes(), bob.notes());
    // Nor does one with its copy write under the first one's name.
    whole_backup.add("Fourth").await;
    whole_backup.sync().await;
    team.settle().await;
    backup.sync().await;
    assert_eq!(bob.titles(), ["Fourth", "Second", "Third"]);
    empty.share(&team.folder);
    empty.sync().await;
    for machine in [ann, &backup, &whole_backup, &empty] {
        assert_eq!(machine.notes(), bob.notes());
    }
    team.settle().await;
    assert_eq!(bob.titles(), ["Fourth", "Second", "Third"]);
}

#[tokio::test]
async fn an_index_whose_copy_is_gone_deletes_nothing() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    for title in ["One", "Two", "Three"] {
        ann.add(title).await;
    }
    team.settle().await;
    for copy in copies_of(&ann.database) {
        std::fs::remove_file(copy).unwrap();
    }
    // Changed while no copy knew of it: the newer version stays.
    ann.sql(
        "UPDATE context_notes SET content = 'Later', updated_at = datetime('now', '+1 hour') \
         WHERE title = 'One'",
    );
    bob.delete("Two");
    team.settle().await;
    assert_eq!(ann.titles(), ["One", "Three"]);
    assert_eq!(ann.notes(), bob.notes());
    assert!(ann.notes()["One"].starts_with("Later"));
    assert_eq!(copies_of(&ann.database).len(), 1);
}

/// A process that ends anywhere in a synchronization leaves the index, the copy
/// or the folder at a state before it, and the rest at one after.
#[tokio::test]
async fn an_interrupted_synchronization_is_made_good() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    for title in ["Kept", "Edited", "Gone"] {
        ann.add(title).await;
    }
    team.settle().await;
    let copy = copies_of(&ann.database).pop().unwrap();
    for round in 0..3 {
        bob.edit("Edited", "content", &format!("By Bob, {round}."));
        bob.add(&format!("Bob's {round}")).await;
        bob.sync().await;
        ann.edit("Kept", "content", &format!("By Ann, {round}."));
        if round == 1 {
            ann.delete("Gone");
        }
        let before = std::fs::read(&copy).unwrap();
        let files = team.files();
        ann.sync().await;
        // The index was brought up to date, and the copy does not say so; or
        // the file of what it changed was not written, either.
        std::fs::write(&copy, before).unwrap();
        if round > 0 {
            for file in team.files() {
                if !files.contains(&file) {
                    std::fs::remove_file(file).unwrap();
                }
            }
        }
        team.settle().await;
        assert_eq!(ann.notes(), bob.notes(), "{round}");
        let notes = ann.notes();
        assert!(notes["Edited"].starts_with(&format!("By Bob, {round}.")));
        assert!(notes["Kept"].starts_with(&format!("By Ann, {round}.")));
        assert_eq!(notes.contains_key("Gone"), round < 1);
        if copies_of(&ann.database) != [copy.clone()] {
            break;
        }
    }
}

#[tokio::test]
async fn a_folder_that_is_away_changes_nothing() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    ann.add("Here").await;
    team.settle().await;
    let away = team.place.path().join("away");
    std::fs::rename(&team.folder, &away).unwrap();
    ann.add("Meanwhile").await;
    let mut synced = ann.sharing().sync().await.unwrap();
    let (share, synced) = synced.pop().unwrap();
    assert_eq!(share.projects, std::slice::from_ref(&ann.project));
    assert!(synced.unwrap_err().to_string().contains("is not there"));
    assert!(!team.folder.exists());
    assert_eq!(ann.titles(), ["Here", "Meanwhile"]);
    std::fs::rename(&away, &team.folder).unwrap();
    team.settle().await;
    assert_eq!(bob.titles(), ["Here", "Meanwhile"]);

    // Emptied, it is filled again by those who have the notes.
    for file in team.files() {
        std::fs::remove_file(file).unwrap();
    }
    ann.sync().await;
    let carl = Machine::new(&team.place, "carl");
    carl.share(&team.folder);
    carl.sync().await;
    assert_eq!(carl.titles(), ["Here", "Meanwhile"]);
}

#[tokio::test]
async fn the_files_stay_few_and_say_nothing_deleted() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    for number in 0..40 {
        ann.add(&format!("Note {number:02}")).await;
        ann.sync().await;
        assert!(team.files().len() <= 16, "{number}");
        if number % 7 == 0 {
            bob.sync().await;
        }
    }
    team.settle().await;
    assert_eq!(bob.titles().len(), 40);
    ann.add("Passphrase").await;
    team.settle().await;
    assert!(team.says("Passphrase"));
    bob.delete("Passphrase");
    team.settle().await;
    assert!(!team.says("Passphrase"));
    assert_eq!(ann.titles().len(), 40);
    let carl = Machine::new(&team.place, "carl");
    carl.share(&team.folder);
    carl.sync().await;
    assert_eq!(carl.notes(), ann.notes());
}

#[tokio::test]
async fn a_file_that_cannot_be_read_is_named_and_the_rest_is_read() {
    let team = team(&["ann", "bob", "carl"]);
    let [ann, bob, carl] = &team.machines[..] else {
        unreachable!()
    };
    ann.add("Ann's").await;
    ann.sync().await;
    let broken = dunce::canonicalize(team.files().pop().unwrap()).unwrap();
    bob.add("Bob's").await;
    bob.sync().await;
    let whole = std::fs::read(&broken).unwrap();
    std::fs::write(&broken, &whole[..whole.len() - 1]).unwrap();
    let synced = carl.sync().await;
    assert_eq!(carl.titles(), ["Bob's"]);
    assert_eq!(synced.problems.len(), 1);
    assert!(synced.problems[0].contains(&*broken.to_string_lossy()));
    std::fs::write(&broken, whole).unwrap();
    assert_eq!(carl.sync().await.added, 1);
    assert_eq!(carl.titles(), ["Ann's", "Bob's"]);
}

#[tokio::test]
async fn ending_it_leaves_every_note() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    ann.add("One").await;
    bob.add("Two").await;
    team.settle().await;
    // The notes of a project are shared through one folder.
    let other = team.place.path().join("other");
    let refused = ann.list.share(&other, &ann.project);
    assert!(refused.is_err() && !other.exists());

    let ended = ann.list.unshare(&ann.project).unwrap();
    assert_eq!(ended.len(), 1);
    assert!(ann.sharing().shares().await.unwrap().is_empty());
    assert_eq!(copies_of(&ann.database), [] as [PathBuf; 0]);
    assert!(ann.sharing().sync().await.unwrap().is_empty());
    ann.delete("Two");
    ann.add("Three").await;
    bob.add("Four").await;
    bob.sync().await;
    assert_eq!(ann.titles(), ["One", "Three"]);
    assert_eq!(bob.titles(), ["Four", "One", "Two"]);

    // Begun again, both have what either has.
    ann.share(&team.folder);
    team.settle().await;
    assert_eq!(ann.titles(), ["Four", "One", "Three", "Two"]);
    assert_eq!(ann.notes(), bob.notes());
}

#[tokio::test]
async fn a_database_written_before_notes_were_shared_gets_the_columns() {
    let place = TempDir::new().unwrap();
    let ann = Machine::new(&place, "ann");
    // The whole disk was scanned, and the project with it.
    let disk = ann.project.ancestors().last().unwrap();
    ann.sql(&format!(
        "INSERT INTO context_notes (note_type, title, content) VALUES ('adr', 'Old', 'x');
         INSERT INTO context_entity_links (context_note_id, entity_type, entity_name)
             VALUES (1, 'function', 'total');
         INSERT INTO metadata (key, value, updated_at) VALUES ('indexed_roots', '[{:?}]', '');
         DROP TABLE context_shares;
         ALTER TABLE context_notes DROP COLUMN project;
         ALTER TABLE context_notes DROP COLUMN uid;
         ALTER TABLE context_entity_links DROP COLUMN uid;
         ALTER TABLE context_concept_links DROP COLUMN uid;
         PRAGMA wal_checkpoint(TRUNCATE);",
        disk.to_string_lossy()
    ));
    let database = place.path().join("ann/old.db");
    std::fs::copy(&ann.database, &database).unwrap();
    let ann = Machine::new(&place, "another");
    let old = Machine::at(&database, &ann.project);
    let folder = place.path().join("shared");
    for machine in [&old, &ann] {
        machine.share(&folder);
        machine.sync().await;
    }
    assert_eq!(ann.notes()["Old"], "x|active|5|total|");
}

/// Small numbers that look random, the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }
}

#[tokio::test]
async fn whatever_happens_all_end_the_same() {
    for seed in 1..=6 {
        let mut team = team(&["ann", "bob", "carl", "dora"]);
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        for step in 0..120 {
            let who = dice.roll(4);
            let machine = &team.machines[who];
            let titles = machine.titles();
            let some = (!titles.is_empty()).then(|| titles[dice.roll(titles.len().max(1))].clone());
            match (dice.roll(12), some) {
                (0..=2, _) => {
                    machine.add(&format!("{step:03} by {who}")).await;
                }
                (3 | 4, Some(title)) => {
                    machine.edit(&title, "content", &format!("Step {step}."));
                }
                (5, Some(title)) => machine.edit(&title, "status", "archived"),
                (6, Some(title)) => {
                    machine.edit(&title, "priority", &(1 + dice.roll(10)).to_string());
                }
                (7, Some(title)) => machine.delete(&title),
                (8, _) if dice.roll(6) == 0 => {
                    // It comes back as it is now, from a backup of all of it.
                    let name = format!("{who} again {step}");
                    let again = machine
                        .duplicate(&team.place, &name, dice.roll(2) == 0)
                        .await;
                    team.machines[who] = again;
                }
                _ => {
                    let synced = machine.sync().await;
                    assert_eq!(synced.problems, [] as [&str; 0], "seed {seed}, step {step}");
                }
            }
        }
        team.settle().await;
        let notes = team.machines[0].notes();
        assert!(!notes.is_empty());
        for machine in &team.machines[1..] {
            assert_eq!(machine.notes(), notes, "seed {seed}");
        }
        for machine in &team.machines {
            assert_eq!(machine.sync().await, Synced::default(), "seed {seed}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn synchronizations_at_once_wait_for_each_other() {
    let team = Arc::new(team(&["ann", "bob"]));
    let mut tasks = Vec::new();
    for number in 0..24 {
        let team = Arc::clone(&team);
        tasks.push(tokio::spawn(async move {
            let machine = &team.machines[number % 2];
            machine.add(&format!("Note {number:02}")).await;
            machine.sync().await;
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    team.settle().await;
    assert_eq!(team.machines[0].titles().len(), 24);
    assert_eq!(team.machines[0].notes(), team.machines[1].notes());
}

/// What the user decided holds for every index of the machine that holds the
/// project: the one of the command line, the server's, and one made later.
#[tokio::test]
async fn every_index_of_a_machine_follows_the_list() {
    let team = team(&["ann", "bob"]);
    let [ann, bob] = &team.machines[..] else {
        unreachable!()
    };
    let another = |name: &str, project: &Path| {
        let machine = Machine::at(&ann.database.with_file_name(name), project);
        assert_eq!(list_beside(&machine.database), list_beside(&ann.database));
        machine
    };
    let servers = another("default.db", &ann.project.join("src"));
    ann.add("By hand").await;
    servers.add("By an agent").await;
    for machine in [ann, &servers, bob] {
        machine.sync().await;
    }
    assert_eq!(bob.titles(), ["By an agent", "By hand"]);
    assert_eq!(servers.notes(), bob.notes());

    // One that holds another project only has no part in it, whatever it knows
    // of the list; with this one scanned, too, it has.
    let elsewhere = team.place.path().join("ann/diary");
    std::fs::create_dir(&elsewhere).unwrap();
    let diary = another("diary.db", &elsewhere);
    diary.add("Private").await;
    assert!(diary.sharing().sync().await.unwrap().is_empty());
    assert_eq!(
        diary.sharing().claim(&ann.project, true).await.unwrap(),
        None
    );
    diary.sql(&format!(
        "INSERT INTO metadata (key, value, updated_at) VALUES ('indexed_roots', '[{:?}, {:?}]', '')",
        ann.project.to_string_lossy(),
        elsewhere.to_string_lossy()
    ));
    diary.sync().await;
    assert_eq!(diary.titles(), ["By an agent", "By hand", "Private"]);

    // It ends for all of them as well.
    ann.list.unshare(&team.folder).unwrap();
    bob.add("Later").await;
    bob.sync().await;
    for machine in [ann, &servers, &diary] {
        assert!(machine.sharing().sync().await.unwrap().is_empty());
        assert_eq!(copies_of(&machine.database), [] as [PathBuf; 0]);
    }
    ann.share(&team.folder);
    assert_eq!(bob.sync().await, Synced::default());
    assert!(!team.says("Private"));
}

#[tokio::test]
async fn notes_that_come_with_a_repository_are_used_once_the_user_says_so() {
    let place = TempDir::new().unwrap();
    let (ann, bob) = (Machine::new(&place, "ann"), Machine::new(&place, "bob"));
    assert_eq!(ann.sharing().unapproved().unwrap(), None);
    ann.share(&repository_folder(&ann.project));
    ann.add("First").await;
    ann.edit("First", "created_at", "2026-01-05 09:00:00");
    ann.add("Second").await;
    ann.sync().await;
    // Those of one's own need no approval.
    assert_eq!(ann.sharing().unapproved().unwrap(), None);

    // As `git clone` does; opened in a directory of it.
    let brought = repository_folder(&bob.project);
    clone(&repository_folder(&ann.project), &brought);
    let bob = Machine::at(&bob.database, &bob.project.join("src"));
    assert_eq!(bob.sharing().unapproved().unwrap(), Some(brought.clone()));
    let project = bob.list.project_at(&bob.project).unwrap().unwrap();
    assert_eq!(repository_folder(&project), brought);
    assert!(bob.sharing().sync().await.unwrap().is_empty());
    assert_eq!(bob.titles(), [] as [&str; 0]);

    // They can be read before, which leaves nothing anywhere.
    let found = notes_in(&brought).unwrap();
    assert_eq!(found.problems, [] as [&str; 0]);
    let titles: Vec<_> = found.notes.iter().map(|note| note.title.as_str()).collect();
    assert_eq!(titles, ["First", "Second"]);
    assert_eq!(found.notes[0].content, "About First.");
    assert_eq!(copies_of(&bob.database), [] as [PathBuf; 0]);
    assert_eq!(notes_in(place.path()).unwrap().notes, []);
    assert_eq!(std::fs::read_dir(&brought).unwrap().count(), 2);

    bob.list.share(&brought, &project).unwrap();
    assert_eq!(bob.sharing().unapproved().unwrap(), None);
    assert_eq!(bob.sync().await.added, 2);
    assert_eq!(bob.titles(), ["First", "Second"]);
}

/// A server's index holds two clones of a repository, each with its notes.
#[tokio::test]
async fn two_clones_of_a_repository_in_one_index_have_their_own_notes() {
    let place = TempDir::new().unwrap();
    let (ann, bob) = (Machine::new(&place, "ann"), Machine::new(&place, "bob"));
    ann.share(&repository_folder(&ann.project));
    ann.add("Common").await;
    ann.sync().await;
    clone(
        &repository_folder(&ann.project),
        &repository_folder(&bob.project),
    );
    let ann_in_the_other = Machine::at(&ann.database, &bob.project);
    ann_in_the_other.share(&repository_folder(&bob.project));
    for _ in 0..2 {
        let synced = ann_in_the_other.sharing().sync().await.unwrap();
        assert_eq!(synced.len(), 2);
        assert!(synced.iter().all(|(_, synced)| synced.is_ok()));
    }
    let of = |project: &Path| -> Vec<String> {
        ann.connection()
            .prepare("SELECT content FROM context_notes WHERE project = ?1")
            .unwrap()
            .query_map([project.to_string_lossy()], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(of(&ann.project), ["About Common."]);
    assert_eq!(of(&bob.project), ["About Common."]);
    ann.connection()
        .execute(
            "UPDATE context_notes SET content = 'Here.' WHERE project = ?1",
            [ann.project.to_string_lossy()],
        )
        .unwrap();
    ann.sharing().sync().await.unwrap();
    assert_eq!(of(&ann.project), ["Here."]);
    assert_eq!(of(&bob.project), ["About Common."]);
}

/// In a repository, a checkout of an older commit has fewer files, and one from
/// before notes were shared none.
#[tokio::test]
async fn a_checkout_of_another_commit_loses_no_note() {
    let place = TempDir::new().unwrap();
    let ann = Machine::new(&place, "ann");
    let folder = repository_folder(&ann.project);
    ann.share(&folder);
    ann.add("First").await;
    ann.sync().await;
    let older = place.path().join("older");
    clone(&folder, &older);
    ann.add("Second").await;
    ann.sync().await;
    let newer = place.path().join("newer");
    clone(&folder, &newer);

    let check_out = |commit: Option<&Path>| {
        std::fs::remove_dir_all(&folder).unwrap();
        if let Some(commit) = commit {
            clone(commit, &folder);
        }
    };
    check_out(None);
    let synced = ann.sharing().sync().await.unwrap().pop().unwrap().1;
    assert!(synced.is_err() && !folder.exists());
    std::fs::create_dir_all(&folder).unwrap();
    for commit in [&older, &newer, &older] {
        check_out(Some(commit));
        assert_eq!(ann.sync().await.problems, [] as [&str; 0]);
        assert_eq!(ann.titles(), ["First", "Second"]);
        // Whoever reads the folder as it is has both, too.
        assert_eq!(notes_in(&folder).unwrap().notes.len(), 2);
    }
}

#[tokio::test]
async fn a_damaged_list_is_an_error_and_ends_nothing() {
    let team = team(&["ann"]);
    let ann = &team.machines[0];
    ann.add("Cents").await;
    ann.sync().await;
    let list = list_beside(&ann.database);
    let whole = std::fs::read(&list).unwrap();
    std::fs::write(&list, "{").unwrap();
    let error = ann.sharing().sync().await.unwrap_err().to_string();
    assert!(error.contains(&*list.to_string_lossy()), "{error}");
    assert!(ann.list.share(&team.folder, &ann.project).is_err());
    assert_eq!(std::fs::read(&list).unwrap(), b"{");
    assert_eq!(copies_of(&ann.database).len(), 1);
    std::fs::write(&list, whole).unwrap();
    assert_eq!(ann.sync().await, Synced::default());
}

/// Copy the directory `from` to `to`.
fn clone(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            clone(&from, &to);
        } else {
            std::fs::copy(from, to).unwrap();
        }
    }
}
