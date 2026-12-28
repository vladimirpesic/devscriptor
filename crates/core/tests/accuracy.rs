//! What the index says of a small program in every language, against what the
//! program means.
//!
//! `tests/accuracy/<language>/` holds the same shop, written by hand in each
//! language, with what a line declares, calls, extends and reads written in a
//! comment on it:
//!
//! ```text
//! class Cart(Base):  # [[class Cart; extends Base]]
//!     def checkout(self):  # [[function Cart.checkout]]
//!         self.validate()  # [[calls Cart.validate]]
//! ```
//!
//! - `<kind> <name>` — the line declares the entity, of the index's kinds, a
//!   member as `Type.name`.
//! - `calls <name>`, `reads <name>` — code on the line calls the function or
//!   type, or reads the constant.
//! - `uses <name>` — code on the line names the type. In a file with one such
//!   comment every line that names a type has one; elsewhere, where a program
//!   is about its calls, the types it names are left out.
//! - `extends <name>`, `implements <name>`, `references <name>` (a SQL foreign
//!   key) — of the entity the line declares, or of `<name>` in
//!   `implements <name> from <name>`.
//!
//! `name@file` tells the definitions of a name in two files apart, and
//! `name#2` is the second function of its name in its file. A comment
//! inside a chained call would be on no line an edge is recorded on: a call's
//! line is the one its expression starts on.
//!
//! A line without a comment says that nothing of the project is declared or
//! used there: `names.clear()` on a list calls no `clear` of the project,
//! although `Order` has one. Every entity and edge the index holds and no
//! comment names is an error, and so is every comment the index does not hold.
//! Modules, which stand for files, are left out.
//!
//! `tests/accuracy/gaps.txt` lists the errors there are, one a line. The test
//! fails on any other, and on one listed that is no more. Written again from
//! what the index holds, it shows a change's effect in its diff:
//!
//! ```text
//! cargo test -p devscriptor-core --test accuracy -- --ignored list_the_errors
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use devscriptor_core::database::DatabaseConfig;
use devscriptor_core::pipeline::{CodebasePipeline, PipelineConfig};
use tempfile::TempDir;

/// Every parser, by its directory in `tests/accuracy/`.
const LANGUAGES: [&str; 27] = [
    "bash",
    "c",
    "cpp",
    "csharp",
    "cuda",
    "dart",
    "fsharp",
    "go",
    "graphql",
    "html",
    "java",
    "javascript",
    "kotlin",
    "objective_c",
    "php",
    "python",
    "ruby",
    "rust",
    "scala",
    "solidity",
    "sql",
    "svelte",
    "swift",
    "tsx",
    "typescript",
    "vb",
    "vue",
];

/// The list of errors there are, in `tests/accuracy/`.
const GAPS: &str = "gaps.txt";

/// What the comments call a relationship, and the index.
const EDGES: [(&str, &str); 6] = [
    ("calls", "calls"),
    ("reads", "references"),
    ("extends", "inherits"),
    ("implements", "implements"),
    ("uses", "uses"),
    // A table's, which is no line's.
    ("references", "uses"),
];

/// Whether an edge the comments call `kind` is one of the line it is made on.
fn is_of_line(kind: &str) -> bool {
    matches!(kind, "calls" | "reads" | "uses")
}

/// Where something is: the file, relative to the program's directory, and the
/// line.
type Place = (String, u32);

/// An entity: its kind, its name (`Cart.checkout`), and the lines it spans.
#[derive(Debug, Clone)]
struct Declared {
    kind: String,
    name: String,
    file: String,
    lines: (u32, u32),
}

/// A relationship: its kind as the comments call it, the name of its source
/// (of a call or read, not checked), its target, and where it is made.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    place: Place,
    kind: String,
    source: Option<String>,
    target: String,
}

/// What a program declares and uses.
#[derive(Debug, Default)]
struct Meaning {
    entities: Vec<Declared>,
    /// Each edge, and whether the index marks it ambiguous.
    edges: BTreeMap<Edge, bool>,
}

fn programs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/accuracy")
}

/// The files under `dir`, sorted, relative to it with `/` between folders.
fn files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![PathBuf::new()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(dir.join(&folder)).expect("a program's folder") {
            let entry = entry.expect("an entry");
            let path = folder.join(entry.file_name());
            if entry.file_type().expect("its type").is_dir() {
                open.push(path);
            } else {
                found.push(slashed(&path));
            }
        }
    }
    found.sort();
    found
}

fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// What the comments of the program in `dir` say.
fn labelled(dir: &Path) -> Meaning {
    let mut meaning = Meaning::default();
    for file in files(dir) {
        let source = std::fs::read_to_string(dir.join(&file)).expect("a source file");
        for (index, line) in source.lines().enumerate() {
            let number = u32::try_from(index + 1).expect("a line");
            // The last, as Objective-C opens a nested message with `[[` too.
            let Some((labels, _)) = line
                .rsplit_once("[[")
                .and_then(|(_, labels)| labels.split_once("]]"))
            else {
                continue;
            };
            let mut declared = None;
            for label in labels.split(';').map(str::trim) {
                let (kind, name) = label.split_once(' ').expect("a label is `kind name`");
                if !EDGES.iter().any(|(said, _)| *said == kind) {
                    declared = Some(name.to_string());
                    meaning.entities.push(Declared {
                        kind: kind.to_string(),
                        name: name.to_string(),
                        file: file.clone(),
                        lines: (number, number),
                    });
                    continue;
                }
                let (target, source) = match name.split_once(" from ") {
                    Some((target, source)) => (target, Some(source.to_string())),
                    None => (name, declared.clone()),
                };
                let used = is_of_line(kind);
                assert!(used || source.is_some(), "{file}:{number}: of what?");
                meaning.edges.insert(
                    Edge {
                        // A supertype is the type's, on whichever line it is.
                        place: (file.clone(), if used { number } else { 0 }),
                        kind: kind.to_string(),
                        source: source.filter(|_| !used),
                        target: target.to_string(),
                    },
                    false,
                );
            }
        }
    }
    meaning
}

/// What a scan of the program in `dir` puts in the index.
async fn indexed(dir: &Path) -> Meaning {
    let index = TempDir::new().expect("a directory for the index");
    let db = index.path().join("index.db");
    CodebasePipeline::new(PipelineConfig {
        database: DatabaseConfig {
            path: db.to_string_lossy().into_owned(),
            cache_size: 512,
            ..DatabaseConfig::default()
        },
        enable_cross_file: true,
        use_gitignore: false,
        skip_embeddings: true,
        ..PipelineConfig::default()
    })
    .expect("a pipeline")
    .analyze_directory(dir)
    .await
    .expect("a scan");
    read(&db, dir)
}

/// The entities and edges in the index `db` of the program in `dir`.
fn read(db: &Path, dir: &Path) -> Meaning {
    let root = dunce::canonicalize(dir).expect("the program's folder");
    let relative =
        |path: String| slashed(Path::new(&path).strip_prefix(&root).expect("a file of it"));
    let named = |owner: Option<String>, name: String| match owner {
        Some(owner) if !name.contains('.') => format!("{owner}.{name}"),
        _ => name,
    };
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("the index");
    let mut meaning = Meaning::default();
    let mut entities = conn
        .prepare(
            "SELECT type, json_extract(data, '$.parent_class'), name, file_path, start_line, \
             end_line FROM entities WHERE type NOT IN ('module', 'namespace') \
             ORDER BY file_path, start_line, name",
        )
        .expect("the entities");
    let rows = entities
        .query_map([], |row| {
            Ok(Declared {
                kind: row.get(0)?,
                name: named(row.get(1)?, row.get(2)?),
                file: relative(row.get(3)?),
                lines: (row.get(4)?, row.get(5)?),
            })
        })
        .expect("the entities");
    meaning
        .entities
        .extend(rows.map(|row| row.expect("an entity")));
    let mut edges = conn
        .prepare(
            "SELECT s.file_path, json_extract(s.data, '$.parent_class'), s.name, \
             r.relationship_type, json_extract(t.data, '$.parent_class'), t.name, t.file_path, \
             r.metadata, \
             (SELECT count(*) FROM entities o WHERE o.file_path = t.file_path \
              AND o.name = t.name AND o.type = t.type AND o.start_line <= t.start_line \
              AND json_extract(o.data, '$.parent_class') IS json_extract(t.data, '$.parent_class')), \
             (SELECT count(*) FROM entities o WHERE o.file_path = t.file_path \
              AND o.name = t.name AND o.type = t.type \
              AND json_extract(o.data, '$.parent_class') IS json_extract(t.data, '$.parent_class')) > 1 \
             FROM relationships r JOIN entities s ON s.id = r.source_id \
             JOIN entities t ON t.id = r.target_id \
             WHERE t.type NOT IN ('module', 'namespace')",
        )
        .expect("the edges");
    let mut rows = edges.query([]).expect("the edges");
    while let Some(row) = rows.next().expect("an edge") {
        let kind: String = row.get(3).expect("its kind");
        let file = relative(row.get(0).expect("its file"));
        // A type a signature or a field names is a use of its line; the table
        // a foreign key names is the table's.
        let is_schema = file.ends_with(".sql");
        let Some((said, _)) = EDGES
            .iter()
            .find(|(said, held)| *held == kind && (*said != "uses" || !is_schema))
        else {
            continue;
        };
        let metadata: serde_json::Value = row
            .get::<_, Option<String>>(7)
            .expect("its metadata")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let ambiguous = metadata["ambiguous"] == true;
        let mut target = named(row.get(4).expect("an owner"), row.get(5).expect("a name"));
        let (place, several): (u32, bool) = (
            row.get(8).expect("its place among those of its name"),
            row.get(9).expect("whether there are others"),
        );
        if several {
            target.push_str(&format!("#{place}"));
        }
        let target_file = relative(row.get(6).expect("its target's file"));
        let used = is_of_line(said);
        let lines = |field: &str, ambiguous: bool| -> Vec<(u32, bool)> {
            let number = |line: &serde_json::Value| u32::try_from(line.as_u64()?).ok();
            let lines = metadata[field].as_array();
            lines
                .into_iter()
                .flatten()
                .filter_map(number)
                .map(|line| (line, ambiguous))
                .collect()
        };
        let mut lines_of_uses = lines("lines", ambiguous);
        lines_of_uses.extend(lines("ambiguous_lines", true));
        for (line, ambiguous) in if used {
            lines_of_uses
        } else {
            vec![(0, ambiguous)]
        } {
            let source = named(row.get(1).expect("an owner"), row.get(2).expect("a name"));
            meaning.edges.insert(
                Edge {
                    place: (file.clone(), line),
                    kind: (*said).to_string(),
                    source: (!used).then_some(source),
                    target: format!("{target}@{target_file}"),
                },
                ambiguous,
            );
        }
    }
    meaning
}

/// Whether the target `held`, with its file (`Cart.checkout@src/cart.rs`), is
/// the one a comment names (`Cart.checkout`, `label@cart`, `Cart.add#2`). A
/// constructor named after its type is the type (`Cart.Cart`).
fn is_target(held: &str, said: &str) -> bool {
    let (held, held_in) = held.split_once('@').expect("a held target has its file");
    let (said, said_in) = match said.split_once('@') {
        Some((name, file)) => (name, Some(file)),
        None => (said, None),
    };
    let stem = Path::new(held_in).file_stem().unwrap_or_default();
    // Which one of its name matters where the comment tells.
    let held = match held.split_once('#') {
        Some((name, _)) if !said.contains('#') => name,
        _ => held,
    };
    (held == said || held == format!("{said}.{said}"))
        && said_in.is_none_or(|file| stem.eq_ignore_ascii_case(file))
}

/// Where the index differs from the comments, a line each.
fn errors(language: &str, said: &Meaning, held: &Meaning) -> BTreeSet<String> {
    let mut errors = BTreeSet::new();
    let mut found = vec![false; said.entities.len()];
    for entity in &held.entities {
        let label = said.entities.iter().enumerate().position(|(at, label)| {
            !found[at]
                && label.kind == entity.kind
                && label.name == entity.name
                && label.file == entity.file
                && (entity.lines.0..=entity.lines.1).contains(&label.lines.0)
        });
        match label {
            Some(at) => found[at] = true,
            None => {
                let Declared {
                    kind,
                    name,
                    file,
                    lines: (line, _),
                } = entity;
                errors.insert(format!(
                    "{language}/{file}:{line}: declares no {kind} {name}"
                ));
            }
        }
    }
    for (
        Declared {
            kind,
            name,
            file,
            lines: (line, _),
        },
        _,
    ) in said.entities.iter().zip(found).filter(|(_, found)| !found)
    {
        errors.insert(format!("{language}/{file}:{line}: misses {kind} {name}"));
    }
    let of = |edge: &Edge| {
        edge.source
            .as_ref()
            .map_or(String::new(), |source| format!(" from {source}"))
    };
    let same = |held: &Edge, said: &Edge| {
        held.place == said.place
            && held.kind == said.kind
            && held.source == said.source
            && is_target(&held.target, &said.target)
    };
    for (edge, ambiguous) in &held.edges {
        if !said.edges.keys().any(|label| same(edge, label)) {
            let ((file, line), kind) = (&edge.place, &edge.kind);
            let (target, _) = edge.target.split_once('@').expect("its file");
            let how = if *ambiguous {
                ", as one of several"
            } else {
                ""
            };
            errors.insert(format!(
                "{language}/{file}:{line}: no {kind} {target}{}{how}",
                of(edge)
            ));
        }
    }
    for label in said.edges.keys() {
        if !held.edges.keys().any(|edge| same(edge, label)) {
            let Edge {
                place: (file, line),
                kind,
                target,
                ..
            } = label;
            errors.insert(format!(
                "{language}/{file}:{line}: misses {kind} {target}{}",
                of(label)
            ));
        }
    }
    errors
}

/// The errors of every program, and how many labels and errors each has.
async fn all_errors() -> (BTreeSet<String>, BTreeMap<&'static str, (usize, usize)>) {
    let mut scans = tokio::task::JoinSet::new();
    for language in LANGUAGES {
        scans.spawn(async move {
            let dir = programs().join(language);
            let (said, mut held) = (labelled(&dir), indexed(&dir).await);
            // The types a file names, where its comments say which.
            held.edges.retain(|edge, _| {
                edge.kind != "uses"
                    || (said.edges.keys())
                        .any(|label| label.kind == "uses" && label.place.0 == edge.place.0)
            });
            let labels = said.entities.len() + said.edges.len();
            (language, labels, errors(language, &said, &held))
        });
    }
    let (mut found, mut counts) = (BTreeSet::new(), BTreeMap::new());
    while let Some(scan) = scans.join_next().await {
        let (language, labels, errors) = scan.expect("a scan");
        counts.insert(language, (labels, errors.len()));
        found.extend(errors);
    }
    (found, counts)
}

/// The index holds what each program means, but for the errors listed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_index_says_what_the_programs_mean() {
    let (found, counts) = all_errors().await;
    for (language, (labels, errors)) in &counts {
        println!("{language:12} {labels:4} labels {errors:4} errors");
    }
    let listed: BTreeSet<String> = std::fs::read_to_string(programs().join(GAPS))
        .expect("the list of errors")
        .lines()
        .map(str::to_string)
        .collect();
    let new: Vec<&String> = found.difference(&listed).collect();
    let gone: Vec<&String> = listed.difference(&found).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "errors tests/accuracy/{GAPS} does not list: {new:#?}\n\
         errors it lists that are no more, to take out: {gone:#?}"
    );
}

/// Write the list of errors from what the index holds.
#[ignore = "run explicitly to list the errors again after an intentional change"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_the_errors() {
    let (found, _) = all_errors().await;
    let list: String = found.iter().map(|error| format!("{error}\n")).collect();
    std::fs::write(programs().join(GAPS), list).expect("the list of errors");
}

/// Every program's directory is of a language the test scans.
#[test]
fn every_program_is_tested() {
    let mut directories: Vec<String> = std::fs::read_dir(programs())
        .expect("tests/accuracy")
        .map(|entry| entry.expect("an entry"))
        .filter(|entry| entry.file_type().expect("its type").is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    directories.sort();
    assert_eq!(directories, LANGUAGES);
}
