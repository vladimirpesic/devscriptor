//! Golden corpus: everything the parser reads from the fixture of each
//! language, exactly.
//!
//! `tests/golden/<fixture>.txt` lists what `tests/test_files/<fixture>` holds:
//! its imports, then every entity with its lines, its signature and its
//! supertypes. A difference either way fails, so an entity gained, lost,
//! renamed or read with another signature is seen in review, as a changed line.
//!
//! After an intended change, write the listings again and review their diff:
//! ```text
//! cargo test --package devscriptor-core --test golden_corpus \
//!     write_the_listings -- --ignored
//! ```

use devscriptor_core::entities::{Entity, RelationshipType};
use devscriptor_core::parser::{ParserConfig, TreeSitterParser};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The fixtures, one or more of each language.
const FIXTURES: &[&str] = &[
    "test_bash.sh",
    "test_c.c",
    "test_cpp.cpp",
    "test_csharp.cs",
    "test_cuda.cu",
    "test_dart.dart",
    "test_fsharp.fs",
    "test_go.go",
    "test_graphql.gql",
    "test_html.html",
    "test_java.java",
    "test_javascript.js",
    "test_kotlin.kt",
    "test_objective_c.m",
    "test_php.php",
    "test_python.py",
    "test_ruby.rb",
    "test_rust.rs",
    "test_scala.scala",
    "test_solidity.sol",
    "test_sql.sql",
    "test_svelte.svelte",
    "test_swift.swift",
    "test_tsx.tsx",
    "test_typescript.ts",
    "test_vb.vb",
    "test_vue.vue",
];

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn golden_path(fixture: &str) -> PathBuf {
    tests_dir().join("golden").join(format!("{fixture}.txt"))
}

/// `text` on one line.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `fixture` holds, a line each.
fn listing(fixture: &str) -> String {
    let parser = TreeSitterParser::new(ParserConfig::default()).expect("parser");
    let path = tests_dir().join("test_files").join(fixture);
    let parsed = parser.parse_file_sync(&path).expect("parse");
    let mut out = String::new();

    let mut imports: Vec<_> = parsed.imports.iter().collect();
    imports.sort_by_key(|import| import.line);
    for import in imports {
        let named = import
            .original_name
            .as_deref()
            .filter(|original| *original != import.local_name)
            .map(|original| format!("{original} as "))
            .unwrap_or_default();
        let (line, local, module) = (import.line, &import.local_name, &import.source_module);
        writeln!(out, "{line}: import {named}{local} from {module}").expect("write");
    }

    let mut entities: Vec<&Entity> = parsed.entities.iter().collect();
    entities.sort_by_key(|entity| {
        let at = entity.location();
        (
            at.start_line,
            at.start_column,
            std::cmp::Reverse(at.end_line),
        )
    });
    for entity in entities {
        let at = entity.location();
        write!(
            out,
            "{}-{}: {} ",
            at.start_line,
            at.end_line,
            entity.entity_type()
        )
        .expect("write");
        let owner = match entity {
            Entity::Function(function) => function.parent_class.as_deref(),
            Entity::Constant(constant) => constant.parent_class.as_deref(),
            _ => None,
        };
        if let Some(owner) = owner {
            write!(out, "{owner}.").expect("write");
        }
        out.push_str(&flat(entity.name()));
        if let Entity::Function(function) = entity {
            if let Some(parameters) = &function.parameters {
                write!(out, " {}", flat(parameters)).expect("write");
            }
            if let Some(gives) = &function.return_type {
                write!(out, " -> {}", flat(gives)).expect("write");
            }
        }
        for (kind, word) in [
            (RelationshipType::Inherits, "inherits"),
            (RelationshipType::Implements, "implements"),
        ] {
            let mut supertypes: Vec<&str> = parsed
                .refs
                .iter()
                .filter(|r| r.source_id == entity.id() && r.kind == kind)
                .map(|r| r.target_name.as_str())
                .collect();
            supertypes.sort_unstable();
            supertypes.dedup();
            if !supertypes.is_empty() {
                write!(out, " {word} {}", supertypes.join(", ")).expect("write");
            }
        }
        out.push('\n');
    }
    out
}

#[ignore = "writes the listings; run it after an intended change of extraction"]
#[test]
fn write_the_listings() {
    for fixture in FIXTURES {
        std::fs::write(golden_path(fixture), listing(fixture)).expect("write the listing");
    }
}

/// Each fixture holds exactly what its listing says.
#[test]
fn every_fixture_reads_as_its_listing_says() {
    let mut changed = String::new();
    for fixture in FIXTURES {
        let expected = std::fs::read_to_string(golden_path(fixture))
            .unwrap_or_default()
            .replace('\r', "");
        let found = listing(fixture);
        if found == expected {
            continue;
        }
        writeln!(changed, "{fixture}:").expect("write");
        for line in expected.lines().filter(|l| !found.lines().any(|f| f == *l)) {
            writeln!(changed, "  - {line}").expect("write");
        }
        for line in found.lines().filter(|l| !expected.lines().any(|e| e == *l)) {
            writeln!(changed, "  + {line}").expect("write");
        }
    }
    assert!(
        changed.is_empty(),
        "what the parser reads has changed (- expected, + found):\n{changed}"
    );
}

/// Every fixture has a listing, and every listing a fixture.
#[test]
fn every_listing_has_a_fixture() {
    let mut listed: Vec<String> = std::fs::read_dir(tests_dir().join("golden"))
        .expect("the listings")
        .map(|entry| {
            let name = entry.expect("entry").file_name();
            name.to_string_lossy().trim_end_matches(".txt").to_string()
        })
        .collect();
    listed.sort();
    assert_eq!(listed, FIXTURES);
}
