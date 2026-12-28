//! The files the cross-file analysis says depend on more than ten others, or on
//! each other, do: a dependency is what a file's imports or its resolved
//! references show, not a name that another file happens to define.

use devscriptor_core::analysis::AnalysisApi;
use devscriptor_core::analysis::api::AnalysisType;
use devscriptor_core::analysis::{AnalysisFinding, Severity};
use devscriptor_core::database::{Database, DatabaseConfig};
use devscriptor_core::pipeline::{CodebasePipeline, PipelineConfig};
use std::fmt::Write as _;
use std::sync::Arc;
use tempfile::TempDir;

/// The cross-file analysis of a project.
struct Analysis {
    findings: Vec<Arc<AnalysisFinding>>,
}

impl Analysis {
    /// Scans `files`, as (path, content), into a fresh index and analyzes it.
    async fn of(files: &[(String, String)]) -> Self {
        let project = TempDir::new().expect("tempdir for the project");
        for (file, content) in files {
            let path = project.path().join(file);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
            std::fs::write(path, content).expect("write");
        }
        let root = dunce::canonicalize(project.path()).expect("canonical root");
        let index = TempDir::new().expect("tempdir for the index");
        let config = DatabaseConfig {
            path: index.path().join("index.db").to_string_lossy().into_owned(),
            ..DatabaseConfig::default()
        };
        CodebasePipeline::new(PipelineConfig {
            database: config.clone(),
            enable_cross_file: true,
            skip_embeddings: true,
            ..PipelineConfig::default()
        })
        .expect("pipeline")
        .analyze_directory(&root)
        .await
        .expect("scan the project");
        let database = Arc::new(Database::new(config).expect("open the index"));
        let results = AnalysisApi::new(database)
            .analyze(AnalysisType::CrossFile, ".", Severity::Info)
            .await
            .expect("analyze");
        Self {
            findings: results.findings,
        }
    }

    /// The files reported as highly coupled, by name, with their number of
    /// dependencies.
    fn coupled(&self) -> Vec<(String, usize)> {
        let mut coupled: Vec<(String, usize)> = self
            .findings
            .iter()
            .filter_map(|finding| {
                let (file, count) = finding
                    .title
                    .strip_prefix("High coupling: ")?
                    .strip_suffix(" dependencies")?
                    .rsplit_once(" has ")?;
                let name = file.rsplit(['/', '\\']).next()?;
                Some((name.to_string(), count.parse().ok()?))
            })
            .collect();
        coupled.sort();
        coupled
    }

    fn circular(&self) -> usize {
        let circular = |finding: &&Arc<AnalysisFinding>| finding.title.starts_with("Circular");
        self.findings.iter().filter(circular).count()
    }

    /// The summary's counts, as it words them.
    fn summary(&self) -> &str {
        self.findings
            .iter()
            .find(|finding| finding.title == "Cross-file analysis summary")
            .map(|finding| finding.description.as_str())
            .expect("a summary")
    }
}

fn file(path: impl Into<String>, content: impl Into<String>) -> (String, String) {
    (path.into(), content.into())
}

/// A JavaScript, TypeScript or Python file that calls functions of the names
/// others define, and imports none of them, depends on none: not for its
/// coupling, nor for a cycle, nor for a cluster of files. One that imports them
/// does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_is_coupled_to_what_it_imports_not_to_the_names_it_calls() {
    let mut files = Vec::new();
    for extension in ["js", "ts", "py"] {
        let python = extension == "py";
        let (mut calls, mut imports) = (String::new(), String::new());
        for part in 0..11 {
            let name = format!("{extension}_part{part}");
            files.push(file(
                format!("{extension}/{name}.{extension}"),
                if python {
                    format!("def {name}():\n    return caller()\n")
                } else {
                    format!("export function {name}() {{ return caller(); }}\n")
                },
            ));
            writeln!(calls, "    {name}()").unwrap();
            if python {
                writeln!(imports, "from .{name} import {name}").unwrap();
            } else {
                writeln!(imports, "import {{ {name} }} from './{name}';").unwrap();
            }
        }
        let caller = |imports: &str| {
            if python {
                format!("{imports}\n\ndef caller():\n{calls}")
            } else {
                format!("{imports}\nexport function caller() {{\n{calls}}}\n")
            }
        };
        files.push(file(format!("{extension}/names.{extension}"), caller("")));
        files.push(file(
            format!("{extension}/imports.{extension}"),
            caller(&imports),
        ));
    }
    let analysis = Analysis::of(&files).await;
    assert_eq!(
        analysis.coupled(),
        [
            ("imports.js".to_string(), 11),
            ("imports.py".to_string(), 11),
            ("imports.ts".to_string(), 11),
        ]
    );
    assert_eq!(analysis.circular(), 0);
    // Each `imports` file with its eleven, and no more.
    assert!(
        analysis
            .summary()
            .contains("Dependencies: 33, Clusters: 3,"),
        "{}",
        analysis.summary()
    );
}

/// A Rust file is coupled to the files whose items it names through a path or
/// a `use`; a method at the end of a chain is no function another file has
/// under its name.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rust_file_is_coupled_to_what_its_references_resolve_to() {
    let mut files = Vec::new();
    let (mut modules, mut chain) = (String::new(), String::new());
    let (mut uses, mut calls) = (String::new(), String::new());
    for part in 0..11 {
        files.push(file(
            format!("src/part{part}.rs"),
            format!("pub fn step{part}() -> u32 {{\n    {part}\n}}\n"),
        ));
        writeln!(modules, "mod part{part};").unwrap();
        writeln!(chain, "    build(1).next(2).step{part}();").unwrap();
        if part % 2 == 0 {
            writeln!(uses, "use crate::part{part}::step{part};").unwrap();
            writeln!(calls, "    step{part}();").unwrap();
        } else {
            writeln!(calls, "    crate::part{part}::step{part}();").unwrap();
        }
    }
    files.push(file("src/lib.rs", modules));
    files.push(file(
        "src/chain.rs",
        format!("pub fn chain() {{\n{chain}}}\n"),
    ));
    files.push(file(
        "src/wired.rs",
        format!("{uses}\npub fn wired() {{\n{calls}}}\n"),
    ));
    let analysis = Analysis::of(&files).await;
    assert_eq!(analysis.coupled(), [("wired.rs".to_string(), 11)]);
}

/// Every function of a project counts, however many it has: here the files a
/// Go file depends on, and one that depends on it, come after 6,000 functions.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dependency_is_found_in_a_project_of_any_size() {
    let mut files = Vec::new();
    for part in 0..60 {
        let mut content = "package filler\n".to_string();
        for function in 0..100 {
            writeln!(content, "func Filler{part}x{function}() {{}}").unwrap();
        }
        files.push(file(format!("filler/part{part}.go"), content));
    }
    let mut calls = String::new();
    for part in 0..11 {
        let back = if part == 0 { "Shop()" } else { "" };
        files.push(file(
            format!("shop/part{part}.go"),
            format!("package shop\n\nfunc Part{part}() {{ {back} }}\n"),
        ));
        writeln!(calls, "\tPart{part}()").unwrap();
    }
    files.push(file(
        "shop/shop.go",
        format!("package shop\n\nfunc Shop() {{\n{calls}}}\n"),
    ));
    let analysis = Analysis::of(&files).await;
    assert_eq!(analysis.coupled(), [("shop.go".to_string(), 11)]);
    assert_eq!(analysis.circular(), 2);
}
