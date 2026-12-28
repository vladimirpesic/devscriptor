//! Cross-File Relationship Analyzer for Devscriptor
//!
//! This module provides functionality to analyze relationships between files,
//! dependencies, imports, and cross-file usage patterns.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::analysis::api::AnalysisSummary;
use crate::analysis::import_target::{
    ImportTargets, imports_show_dependencies, unbound_script_imports,
};
use crate::analysis::{Finding, Severity};
use crate::entities::{Class, Function};
use crate::error::Result;
use crate::parser::ImportInfo;

/// Build a single alternation regex from a list of names.
///
/// Given `names = ["foo", "bar"]` and a pattern builder `|n| format!(r"\b{}\s*\(", n)`,
/// produces `\b(foo|bar)\s*\(` so that capture group 1 holds the matched name.
///
/// Returns `None` if the list is empty or the combined pattern exceeds a
/// reasonable size limit (to avoid pathological regex compilation).
fn build_alternation_regex(names: &[&str]) -> Option<Regex> {
    if names.is_empty() {
        return None;
    }

    // Safety limit: don't build a regex from more than 5000 alternations
    // (prevents pathological compilation times on huge codebases).
    const MAX_NAMES: usize = 5000;
    let iter: Vec<&str> = if names.len() > MAX_NAMES {
        names.iter().take(MAX_NAMES).copied().collect()
    } else {
        names.to_vec()
    };

    // Build alternation of escaped names: (name1|name2|...)
    let name_alts: String = iter
        .iter()
        .map(|n| regex::escape(n))
        .collect::<Vec<_>>()
        .join("|");
    let combined = format!(r"\b({})\s*\(", name_alts);

    match Regex::new(&combined) {
        Ok(re) => Some(re),
        Err(e) => {
            tracing::warn!(
                "Failed to compile alternation regex ({} names): {e}",
                names.len()
            );
            None
        }
    }
}

/// The functions and classes of a codebase, to find in its files by name. A
/// name several of them have stands for the first.
struct NamedEntities<'a> {
    /// A function's name before a `(`.
    function_calls: Option<Regex>,
    functions: HashMap<&'a str, &'a str>,
    /// A class's name, as a word.
    class_names: Option<Regex>,
    classes: HashMap<&'a str, &'a str>,
}

impl<'a> NamedEntities<'a> {
    /// Compiles one pattern for all functions and one for all classes. Each
    /// holds thousands of names: they are made once for a codebase, not for
    /// each of its files.
    fn new(functions: &'a [Function], classes: &'a [Class]) -> Self {
        let function_names: Vec<&str> = functions.iter().map(|f| f.name.as_str()).collect();
        let class_names: Vec<String> = classes.iter().map(|c| regex::escape(&c.name)).collect();
        let mut named = Self {
            function_calls: build_alternation_regex(&function_names),
            functions: HashMap::new(),
            class_names: (!class_names.is_empty())
                .then(|| Regex::new(&format!(r"\b({})\b", class_names.join("|"))).ok())
                .flatten(),
            classes: HashMap::new(),
        };
        for function in functions {
            named
                .functions
                .entry(&function.name)
                .or_insert(&function.file_path);
        }
        for class in classes {
            named.classes.entry(&class.name).or_insert(&class.file_path);
        }
        named
    }

    /// The entities `content` names, as (type, name, file): a function each
    /// time it is called, a class once.
    fn named_in(&self, content: &str) -> Vec<(&'static str, &'a str, &'a str)> {
        let matches = |pattern: &Option<Regex>, files: &HashMap<&'a str, &'a str>| {
            pattern
                .iter()
                .flat_map(|pattern| pattern.captures_iter(content))
                .filter_map(|found| found.get(1))
                .filter_map(|name| files.get_key_value(name.as_str()))
                .map(|(name, file)| (*name, *file))
                .collect::<Vec<_>>()
        };
        let mut seen = HashSet::new();
        let functions = matches(&self.function_calls, &self.functions);
        let classes = matches(&self.class_names, &self.classes);
        functions
            .into_iter()
            .map(|(name, file)| ("function", name, file))
            .chain(
                classes
                    .into_iter()
                    .filter(|(name, _)| seen.insert(*name))
                    .map(|(name, file)| ("class", name, file)),
            )
            .collect()
    }
}

/// The times `content` names each identifier.
fn identifier_counts(content: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in content.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')) {
        if !word.is_empty() {
            *counts.entry(word).or_insert(0) += 1;
        }
    }
    counts
}

/// The number of files each file depends on. A file it both imports and names
/// entities of counts once.
fn files_depended_on(dependencies: &[FileDependency]) -> BTreeMap<&str, usize> {
    let mut targets: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for dependency in dependencies {
        targets
            .entry(&dependency.source_file)
            .or_default()
            .insert(&dependency.target_file);
    }
    targets
        .into_iter()
        .map(|(file, targets)| (file, targets.len()))
        .collect()
}

/// Represents a dependency between files
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDependency {
    /// Source file path
    pub source_file: String,
    /// Target file path
    pub target_file: String,
    /// Dependency type (import, entity_reference)
    pub dependency_type: String,
    /// Strength of dependency (0.0 to 1.0)
    pub strength: f64,
    /// Entities that create this dependency
    pub entities: Vec<String>,
    /// Additional metadata
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Represents a cluster of related files
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCluster {
    /// Cluster ID
    pub cluster_id: usize,
    /// Files in the cluster
    pub files: Vec<String>,
    /// Cohesion score (0.0 to 1.0)
    pub cohesion_score: f64,
    /// Coupling score (0.0 to 1.0)
    pub coupling_score: f64,
    /// Common patterns found in the cluster
    pub common_patterns: Vec<String>,
    /// Additional metadata
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Comprehensive cross-file analysis report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossFileReport {
    /// Analysis summary
    pub summary: AnalysisSummary,
    /// File dependencies
    pub dependencies: Vec<FileDependency>,
    /// File clusters
    pub clusters: Vec<FileCluster>,
    /// Architecture layers
    pub architecture_layers: HashMap<String, Vec<String>>,
    /// Circular dependencies
    pub circular_dependencies: Vec<(String, String)>,
    /// Recommendations
    pub recommendations: Vec<String>,
}

impl CrossFileReport {
    /// Create a new empty report
    #[must_use]
    pub fn new() -> Self {
        Self {
            summary: AnalysisSummary::new(),
            dependencies: Vec::new(),
            clusters: Vec::new(),
            architecture_layers: HashMap::new(),
            circular_dependencies: Vec::new(),
            recommendations: Vec::new(),
        }
    }

    /// Add a dependency to the report
    pub fn add_dependency(&mut self, dependency: FileDependency) {
        self.dependencies.push(dependency);
    }

    /// Convert to findings for integration with analysis API
    #[must_use]
    pub fn to_findings(&self) -> Vec<Finding> {
        let mut findings = Vec::new();

        // Report circular dependencies
        for (source, target) in &self.circular_dependencies {
            findings.push(
                Finding::new(
                    Severity::High,
                    format!("Circular dependency: {source} -> {target}"),
                    source,
                    1,
                    "circular_dependency",
                    "dependency",
                )
                .with_suggestion("Refactor to break the circular dependency cycle"),
            );
        }

        // Report highly coupled files
        for (file, count) in files_depended_on(&self.dependencies) {
            if count > 10 {
                findings.push(
                    Finding::new(
                        Severity::Medium,
                        format!("High coupling: {file} has {count} dependencies"),
                        file,
                        1,
                        file,
                        "file",
                    )
                    .with_suggestion(
                        "Consider breaking the file into smaller, more focused modules",
                    ),
                );
            }
        }

        findings
    }
}

impl Default for CrossFileReport {
    fn default() -> Self {
        Self::new()
    }
}

/// Analyzer for cross-file relationships and dependencies
/// Configuration for a single architectural layer.
#[derive(Debug, Clone)]
pub struct LayerPattern {
    /// Substrings to match in the full file path (case-insensitive).
    pub path_patterns: Vec<String>,
    /// Substrings to match in the file basename (case-insensitive).
    pub basename_patterns: Vec<String>,
}

impl LayerPattern {
    /// Create a new layer pattern.
    #[must_use]
    pub fn new(path_patterns: Vec<String>, basename_patterns: Vec<String>) -> Self {
        Self {
            path_patterns,
            basename_patterns,
        }
    }
}

/// Analyzes relationships between files in a codebase.
#[derive(Debug)]
pub struct CrossFileAnalyzer {
    /// Configurable architectural layer patterns (layer name → patterns).
    layer_patterns: Vec<(String, LayerPattern)>,
}

impl Default for CrossFileAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl CrossFileAnalyzer {
    /// Create a new cross-file analyzer with default configurations
    #[must_use]
    pub fn new() -> Self {
        Self {
            layer_patterns: Self::default_layer_patterns(),
        }
    }

    /// Replace the default layer classification patterns with custom ones.
    ///
    /// Each `(layer_name, LayerPattern)` entry is evaluated in order; the
    /// first matching layer wins.
    #[must_use]
    pub fn with_layer_patterns(mut self, patterns: Vec<(String, LayerPattern)>) -> Self {
        self.layer_patterns = patterns;
        self
    }

    /// Returns the built-in default layer patterns.
    #[must_use]
    pub fn default_layer_patterns() -> Vec<(String, LayerPattern)> {
        vec![
            (
                "presentation".to_string(),
                LayerPattern::new(
                    vec![
                        "/view/".to_string(),
                        "/ui/".to_string(),
                        "/frontend/".to_string(),
                        "/web/".to_string(),
                        "/www/".to_string(),
                        "/component/".to_string(),
                        "/page/".to_string(),
                    ],
                    vec![
                        "template".to_string(),
                        "component".to_string(),
                        "page".to_string(),
                    ],
                ),
            ),
            (
                "api".to_string(),
                LayerPattern::new(
                    vec![
                        "/api/".to_string(),
                        "/endpoint/".to_string(),
                        "/route/".to_string(),
                        "/controller/".to_string(),
                    ],
                    vec![
                        "controller".to_string(),
                        "handler".to_string(),
                        "endpoint".to_string(),
                    ],
                ),
            ),
            (
                "business".to_string(),
                LayerPattern::new(
                    vec![
                        "/service/".to_string(),
                        "/business/".to_string(),
                        "/logic/".to_string(),
                        "/domain/".to_string(),
                        "/usecase/".to_string(),
                        "/interactor/".to_string(),
                    ],
                    vec![
                        "service".to_string(),
                        "manager".to_string(),
                        "business".to_string(),
                    ],
                ),
            ),
            (
                "data".to_string(),
                LayerPattern::new(
                    vec![
                        "/data/".to_string(),
                        "/database/".to_string(),
                        "/db/".to_string(),
                        "/repository/".to_string(),
                    ],
                    vec![
                        "model".to_string(),
                        "entity".to_string(),
                        "repository".to_string(),
                        "dao".to_string(),
                    ],
                ),
            ),
            (
                "infrastructure".to_string(),
                LayerPattern::new(
                    vec![
                        "/config/".to_string(),
                        "/util/".to_string(),
                        "/helper/".to_string(),
                        "/infra/".to_string(),
                        "/common/".to_string(),
                    ],
                    vec![
                        "config".to_string(),
                        "util".to_string(),
                        "helper".to_string(),
                        "tool".to_string(),
                    ],
                ),
            ),
            (
                "tests".to_string(),
                LayerPattern::new(
                    vec![
                        "/test/".to_string(),
                        "/spec/".to_string(),
                        "/tests/".to_string(),
                    ],
                    vec!["test".to_string(), "spec".to_string()],
                ),
            ),
            (
                "docs".to_string(),
                LayerPattern::new(
                    vec![
                        "/doc/".to_string(),
                        "/docs/".to_string(),
                        "/documentation/".to_string(),
                    ],
                    vec![".md".to_string(), ".rst".to_string(), ".txt".to_string()],
                ),
            ),
            (
                "config".to_string(),
                LayerPattern::new(
                    vec![],
                    vec![
                        "config".to_string(),
                        "settings".to_string(),
                        ".env".to_string(),
                        ".yml".to_string(),
                        ".yaml".to_string(),
                        ".json".to_string(),
                        ".ini".to_string(),
                    ],
                ),
            ),
        ]
    }

    /// Analyze cross-file relationships and dependencies
    ///
    /// # Arguments
    ///
    /// * `functions` - List of function entities
    /// * `classes` - List of class entities
    /// * `files_content` - Dictionary mapping file paths to their content
    /// * `imports` - The files' dependencies through their imports
    ///   ([`Self::import_dependencies`])
    ///
    /// # Returns
    ///
    /// A `CrossFileReport` containing comprehensive cross-file analysis
    pub fn analyze(
        &self,
        functions: &[Function],
        classes: &[Class],
        files_content: &HashMap<String, String>,
        imports: Vec<FileDependency>,
    ) -> Result<CrossFileReport> {
        let mut report = CrossFileReport::new();

        for dep in imports {
            report.add_dependency(dep);
        }

        // Analyze entity usage across files
        let entity_deps = self.analyze_entity_usage(functions, classes, files_content);
        for dep in entity_deps {
            report.add_dependency(dep);
        }

        // Detect file clusters
        report.clusters = self.detect_file_clusters(&report.dependencies, files_content);

        // Identify architecture layers
        report.architecture_layers =
            self.identify_architecture_layers(files_content, &report.dependencies);

        // Detect circular dependencies
        report.circular_dependencies = self.detect_circular_dependencies(&report.dependencies);

        // Generate recommendations
        report.recommendations = self.generate_recommendations(&report);

        // Update summary
        report.summary.files_analyzed = files_content.len();
        report.summary.entities_analyzed = functions.len() + classes.len();
        report.summary.total_findings = report.circular_dependencies.len();

        Ok(report)
    }

    /// The dependencies of files on the ones their imports name
    /// ([`ImportTargets`]): one for each pair of files, whatever the number of
    /// imports between them.
    ///
    /// `imports` holds the imports of each file, and `indexed` every file one
    /// can name. An importing file missing from `files_content` is left out.
    #[must_use]
    pub fn import_dependencies(
        &self,
        files_content: &HashMap<String, String>,
        imports: &HashMap<String, Vec<ImportInfo>>,
        indexed: &[String],
    ) -> Vec<FileDependency> {
        let targets = ImportTargets::new(indexed);
        let mut dependencies = Vec::new();
        for file in indexed {
            let Some(content) = files_content.get(file) else {
                continue;
            };
            let unbound = unbound_script_imports(file, content);
            let recorded = imports.get(file).map(Vec::as_slice).unwrap_or_default();
            if recorded.is_empty() && unbound.is_empty() {
                continue;
            }
            let lines: Vec<&str> = content.lines().collect();
            let line_of = |import: &ImportInfo| {
                (import.line as usize)
                    .checked_sub(1)
                    .and_then(|line| lines.get(line))
                    .map_or("", |line| line.trim())
            };

            let mut by_target: BTreeMap<&str, Vec<&ImportInfo>> = BTreeMap::new();
            for import in recorded.iter().chain(&unbound) {
                if let Some(target) = targets.resolve(file, import, line_of(import))
                    && target != file
                {
                    by_target.entry(target).or_default().push(import);
                }
            }
            if by_target.is_empty() {
                continue;
            }

            let uses = identifier_counts(content);
            for (target, imports) in by_target {
                let names: BTreeSet<&str> = imports
                    .iter()
                    .map(|import| import.local_name.as_str())
                    .collect();
                let used = names
                    .iter()
                    .filter_map(|name| uses.get(name))
                    .sum::<usize>();
                let first = imports.iter().map(|import| import.line).min().unwrap_or(0);
                let entities: BTreeSet<String> = imports
                    .iter()
                    .map(|import| {
                        import
                            .original_name
                            .clone()
                            .unwrap_or_else(|| import.source_module.clone())
                    })
                    .collect();
                dependencies.push(FileDependency {
                    source_file: file.clone(),
                    target_file: target.to_string(),
                    dependency_type: "import".to_string(),
                    strength: Self::dependency_strength(used),
                    entities: entities.into_iter().collect(),
                    metadata: HashMap::from([
                        ("line_number".to_string(), serde_json::json!(first)),
                        (
                            "module".to_string(),
                            serde_json::json!(imports[0].source_module),
                        ),
                    ]),
                });
            }
        }
        dependencies
    }

    /// Analyze cross-file entity usage patterns
    fn analyze_entity_usage(
        &self,
        functions: &[Function],
        classes: &[Class],
        files_content: &HashMap<String, String>,
    ) -> Vec<FileDependency> {
        let mut dependencies: Vec<FileDependency> = Vec::new();

        let entities = NamedEntities::new(functions, classes);

        // Analyze each file for entity references
        for (file_path, content) in files_content {
            // Where this file's dependency on each other one is.
            let mut on_file: HashMap<&str, usize> = HashMap::new();
            for (entity_type, entity_name, source_file) in entities.named_in(content) {
                if source_file != file_path.as_str() {
                    if let Some(existing) = on_file.get(source_file) {
                        let existing_dep = &mut dependencies[*existing];
                        existing_dep
                            .entities
                            .push(format!("{entity_type}:{entity_name}"));
                        existing_dep.strength = (existing_dep.strength + 0.1).min(1.0);
                    } else {
                        let mut metadata = HashMap::new();
                        metadata
                            .insert("reference_type".to_string(), serde_json::json!(entity_type));
                        metadata.insert("entity_name".to_string(), serde_json::json!(entity_name));
                        metadata.insert("detected_in_content".to_string(), serde_json::json!(true));

                        on_file.insert(source_file, dependencies.len());
                        dependencies.push(FileDependency {
                            source_file: file_path.clone(),
                            target_file: source_file.to_string(),
                            dependency_type: "entity_reference".to_string(),
                            strength: 0.3,
                            entities: vec![format!("{entity_type}:{entity_name}")],
                            metadata,
                        });
                    }
                }
            }
        }

        dependencies
    }

    /// Detect clusters of related files
    fn detect_file_clusters(
        &self,
        dependencies: &[FileDependency],
        files_content: &HashMap<String, String>,
    ) -> Vec<FileCluster> {
        let files: Vec<String> = files_content.keys().cloned().collect();

        // Build adjacency list
        let mut adjacency: HashMap<String, HashSet<String>> = HashMap::new();
        for dep in dependencies {
            adjacency
                .entry(dep.source_file.clone())
                .or_default()
                .insert(dep.target_file.clone());
            adjacency
                .entry(dep.target_file.clone())
                .or_default()
                .insert(dep.source_file.clone());
        }

        // Find connected components (clusters)
        let mut visited: HashSet<String> = HashSet::new();
        let mut clusters = Vec::new();
        let mut cluster_id = 0;

        for file_path in &files {
            if !visited.contains(file_path) {
                let cluster_files = self.dfs_find_connected(file_path, &adjacency, &mut visited);

                if cluster_files.len() > 1 {
                    let cohesion_score =
                        self.calculate_cohesion_score(&cluster_files, dependencies);
                    let coupling_score =
                        self.calculate_coupling_score(&cluster_files, dependencies);
                    let common_patterns = self.find_common_patterns(&cluster_files, files_content);

                    let mut metadata = HashMap::new();
                    metadata.insert(
                        "file_count".to_string(),
                        serde_json::json!(cluster_files.len()),
                    );
                    let total_lines: usize = cluster_files
                        .iter()
                        .filter_map(|f| files_content.get(f))
                        .map(|c| c.lines().count())
                        .sum();
                    metadata.insert("total_lines".to_string(), serde_json::json!(total_lines));

                    clusters.push(FileCluster {
                        cluster_id,
                        files: cluster_files,
                        cohesion_score,
                        coupling_score,
                        common_patterns,
                        metadata,
                    });
                    cluster_id += 1;
                }
            }
        }

        clusters
    }

    /// Identify architectural layers based on file organization
    fn identify_architecture_layers(
        &self,
        files_content: &HashMap<String, String>,
        _dependencies: &[FileDependency],
    ) -> HashMap<String, Vec<String>> {
        let mut layers: HashMap<String, Vec<String>> = HashMap::new();

        // Initialize layer categories
        layers.insert("presentation".to_string(), Vec::new());
        layers.insert("business".to_string(), Vec::new());
        layers.insert("data".to_string(), Vec::new());
        layers.insert("infrastructure".to_string(), Vec::new());
        layers.insert("api".to_string(), Vec::new());
        layers.insert("config".to_string(), Vec::new());
        layers.insert("tests".to_string(), Vec::new());
        layers.insert("utils".to_string(), Vec::new());
        layers.insert("docs".to_string(), Vec::new());
        layers.insert("other".to_string(), Vec::new());

        for file_path in files_content.keys() {
            let layer = self.classify_file_layer(file_path);
            layers.entry(layer).or_default().push(file_path.clone());
        }

        // Remove empty layers
        layers.retain(|_, v| !v.is_empty());

        layers
    }

    /// The dependencies that lie on the cycles a depth-first search closes, in
    /// order.
    ///
    /// A file whose imports show what it depends on is judged by them alone.
    /// An entity reference goes by name, to the first file that defines it,
    /// and enough of those tie unrelated files into one circle.
    ///
    /// Files are visited in the order of their paths, so that the same
    /// dependencies give the same answer, and with a stack of its own: a chain
    /// of dependencies can be as long as the codebase has files.
    fn detect_circular_dependencies(
        &self,
        dependencies: &[FileDependency],
    ) -> Vec<(String, String)> {
        let mut graph: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let sound = |dep: &&FileDependency| {
            dep.dependency_type == "import" || !imports_show_dependencies(&dep.source_file)
        };
        for dep in dependencies.iter().filter(sound) {
            graph
                .entry(&dep.source_file)
                .or_default()
                .insert(&dep.target_file);
        }

        /// A file on the path from where the search began.
        struct Step<'a> {
            file: &'a str,
            targets: std::collections::btree_set::IntoIter<&'a str>,
            /// The earliest place on the path that a dependency of this file,
            /// or of one the search went on to, leads back to.
            back_to: usize,
        }

        let mut visited: HashSet<&str> = HashSet::new();
        let mut cycles: BTreeSet<(&str, &str)> = BTreeSet::new();
        for start in graph.keys().copied() {
            if !visited.insert(start) {
                continue;
            }
            let step = |file, place| Step {
                file,
                targets: graph.get(file).cloned().unwrap_or_default().into_iter(),
                back_to: place,
            };
            let mut path = vec![step(start, 0)];
            let mut place_of: HashMap<&str, usize> = HashMap::from([(start, 0)]);
            while let Some(current) = path.last_mut() {
                if let Some(target) = current.targets.next() {
                    if let Some(place) = place_of.get(target) {
                        cycles.insert((current.file, target));
                        current.back_to = current.back_to.min(*place);
                    } else if visited.insert(target) {
                        place_of.insert(target, path.len());
                        let next = step(target, path.len());
                        path.push(next);
                    }
                    continue;
                }
                let Some(done) = path.pop() else { break };
                place_of.remove(done.file);
                // Something from here on leads back to before this file, so
                // the dependency that led here is on that cycle.
                if done.back_to < path.len()
                    && let Some(previous) = path.last_mut()
                {
                    cycles.insert((previous.file, done.file));
                    previous.back_to = previous.back_to.min(done.back_to);
                }
            }
        }
        cycles
            .into_iter()
            .map(|(from, to)| (from.to_string(), to.to_string()))
            .collect()
    }

    /// How strongly a file depends on one it imports, by the number of times
    /// it names what it imports, the import included.
    fn dependency_strength(uses: usize) -> f64 {
        match uses {
            0 => 0.5,
            1..=2 => 0.6,
            3..=5 => 0.7,
            _ => 0.8,
        }
    }

    /// Find all nodes connected to the start node using DFS
    fn dfs_find_connected(
        &self,
        start_node: &str,
        adjacency: &HashMap<String, HashSet<String>>,
        visited: &mut HashSet<String>,
    ) -> Vec<String> {
        let mut stack = vec![start_node.to_string()];
        let mut connected = Vec::new();

        while let Some(node) = stack.pop() {
            if !visited.contains(&node) {
                visited.insert(node.clone());
                connected.push(node.clone());

                if let Some(neighbors) = adjacency.get(&node) {
                    for neighbor in neighbors {
                        if !visited.contains(neighbor) {
                            stack.push(neighbor.clone());
                        }
                    }
                }
            }
        }

        connected
    }

    /// Calculate cohesion score for a file cluster
    fn calculate_cohesion_score(
        &self,
        cluster_files: &[String],
        dependencies: &[FileDependency],
    ) -> f64 {
        if cluster_files.len() <= 1 {
            return 1.0;
        }

        let total_possible = cluster_files.len() * (cluster_files.len() - 1);
        let mut internal_deps = 0.0;
        let files: HashSet<&String> = cluster_files.iter().collect();

        for dep in dependencies {
            if files.contains(&dep.source_file) && files.contains(&dep.target_file) {
                internal_deps += dep.strength;
            }
        }

        if total_possible == 0 {
            0.0
        } else {
            (internal_deps / total_possible as f64).min(1.0)
        }
    }

    /// Calculate coupling score for a file cluster
    fn calculate_coupling_score(
        &self,
        cluster_files: &[String],
        dependencies: &[FileDependency],
    ) -> f64 {
        if cluster_files.len() <= 1 {
            return 0.0;
        }

        let mut external_deps = 0.0;
        let files: HashSet<&String> = cluster_files.iter().collect();

        for dep in dependencies {
            if files.contains(&dep.source_file) != files.contains(&dep.target_file) {
                external_deps += dep.strength;
            }
        }

        let max_possible = cluster_files.len() * 10; // Arbitrary max
        (external_deps / max_possible as f64).min(1.0)
    }

    /// Find common patterns in a file cluster
    fn find_common_patterns(
        &self,
        cluster_files: &[String],
        _files_content: &HashMap<String, String>,
    ) -> Vec<String> {
        let mut patterns = Vec::new();

        // Check for common directory prefix
        if let Some(first) = cluster_files.first() {
            let common_prefix = cluster_files.iter().fold(first.clone(), |acc, f| {
                let mut prefix = String::new();
                for (c1, c2) in acc.chars().zip(f.chars()) {
                    if c1 == c2 {
                        prefix.push(c1);
                    } else {
                        break;
                    }
                }
                prefix
            });

            if common_prefix.len() > 3 {
                patterns.push(format!("Common directory: {common_prefix}"));
            }
        }

        // Check for common file extensions
        let extensions: HashSet<&str> = cluster_files
            .iter()
            .filter_map(|f| f.rfind('.').map(|i| &f[i..]))
            .collect();

        if extensions.len() == 1
            && let Some(ext) = extensions.iter().next()
        {
            patterns.push(format!("Same language: {}", &ext[1..]));
        }

        // Check for naming patterns
        let base_names: Vec<String> = cluster_files
            .iter()
            .filter_map(|f| {
                std::path::Path::new(f)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string())
            })
            .collect();

        let all_test_files = base_names
            .iter()
            .all(|n| n.ends_with("Test") || n.starts_with("test_"));
        let all_controllers = base_names.iter().all(|n| n.ends_with("Controller"));
        let all_services = base_names.iter().all(|n| n.ends_with("Service"));

        if all_test_files {
            patterns.push("Test files".to_string());
        } else if all_controllers {
            patterns.push("Controller files".to_string());
        } else if all_services {
            patterns.push("Service files".to_string());
        }

        patterns
    }

    /// Classify a file into an architectural layer.
    ///
    /// Patterns are evaluated in order from the `layer_patterns` vec.
    /// The first layer whose path or basename pattern matches wins.
    /// This is configurable via [`Self::with_layer_patterns`].
    fn classify_file_layer(&self, file_path: &str) -> String {
        // The patterns name folders with `/`, as `/api/`.
        let path_lower = crate::utils::slashed(file_path).to_lowercase();
        let basename = path_lower.rsplit('/').next().unwrap_or("");

        for (layer_name, pattern) in &self.layer_patterns {
            let path_match = pattern
                .path_patterns
                .iter()
                .any(|p| path_lower.contains(&p.to_lowercase()));
            let basename_match = pattern
                .basename_patterns
                .iter()
                .any(|p| basename.contains(&p.to_lowercase()));
            if path_match || basename_match {
                return layer_name.clone();
            }
        }

        "other".to_string()
    }

    /// Generate recommendations based on cross-file analysis
    fn generate_recommendations(&self, report: &CrossFileReport) -> Vec<String> {
        let mut recommendations = Vec::new();

        // Circular dependencies
        if !report.circular_dependencies.is_empty() {
            recommendations.push(format!(
                "🔄 Found {} circular dependencies. Consider refactoring to break cycles.",
                report.circular_dependencies.len()
            ));
        }

        // Highly coupled files
        let highly_coupled = files_depended_on(&report.dependencies)
            .into_values()
            .filter(|count| *count > 10)
            .count();

        if highly_coupled > 0 {
            recommendations.push(format!(
                "🔗 {} files have more than 10 dependencies. Consider breaking them into smaller modules.",
                highly_coupled
            ));
        }

        // Low cohesion clusters
        let low_cohesion: Vec<&FileCluster> = report
            .clusters
            .iter()
            .filter(|c| c.cohesion_score < 0.3)
            .collect();

        if !low_cohesion.is_empty() {
            recommendations.push(format!(
                "📦 {} clusters have low cohesion. Review if files in these clusters belong together.",
                low_cohesion.len()
            ));
        }

        // High coupling clusters
        let high_coupling: Vec<&FileCluster> = report
            .clusters
            .iter()
            .filter(|c| c.coupling_score > 0.7)
            .collect();

        if !high_coupling.is_empty() {
            recommendations.push(format!(
                "🔌 {} clusters have high coupling. Consider reducing dependencies between modules.",
                high_coupling.len()
            ));
        }

        // Layer violations
        let violations = self.detect_layer_violations(&report.dependencies);
        if !violations.is_empty() {
            recommendations.push(format!(
                "🏗️ Found {} potential layer violations. Review architectural boundaries.",
                violations.len()
            ));
        }

        // Positive recommendations
        if report.circular_dependencies.is_empty() {
            recommendations
                .push("✅ No circular dependencies detected. Good architecture!".to_string());
        }

        if !report.dependencies.is_empty() {
            let avg_strength: f64 = report.dependencies.iter().map(|d| d.strength).sum::<f64>()
                / report.dependencies.len() as f64;
            if avg_strength < 0.4 {
                recommendations
                    .push("📉 Dependencies are generally weak. Good for modularity.".to_string());
            }
        }

        recommendations
    }

    /// Detect potential architectural layer violations
    fn detect_layer_violations(&self, dependencies: &[FileDependency]) -> Vec<String> {
        let layer_order: HashMap<&str, i32> = [
            ("presentation", 0),
            ("api", 1),
            ("business", 2),
            ("data", 3),
            ("infrastructure", 4),
            ("config", 5),
            ("tests", 6),
            ("utils", 7),
            ("docs", 8),
            ("other", 9),
        ]
        .iter()
        .cloned()
        .collect();

        let mut violations = Vec::new();

        for dep in dependencies {
            let source_layer = self.classify_file_layer(&dep.source_file);
            let target_layer = self.classify_file_layer(&dep.target_file);

            if let (Some(&source_level), Some(&target_level)) = (
                layer_order.get(source_layer.as_str()),
                layer_order.get(target_layer.as_str()),
            ) {
                // Check for violations (lower-level modules depending on higher-level modules)
                if source_level > target_level && source_level < 8 {
                    violations.push(format!(
                        "Layer violation: {} -> {} ({} -> {})",
                        source_layer, target_layer, dep.source_file, dep.target_file
                    ));
                }
            }
        }

        violations
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_file_layer() {
        let analyzer = CrossFileAnalyzer::new();

        assert_eq!(
            analyzer.classify_file_layer("src/view/page.js"),
            "presentation"
        );
        assert_eq!(
            analyzer.classify_file_layer("src/controller/user.py"),
            "api"
        );
        assert_eq!(
            analyzer.classify_file_layer("src/service/order.rs"),
            "business"
        );
        assert_eq!(
            analyzer.classify_file_layer("src/repository/user.py"),
            "data"
        );
        assert_eq!(
            analyzer.classify_file_layer("src/util/helper.js"),
            "infrastructure"
        );
        assert_eq!(analyzer.classify_file_layer("tests/unit/test.py"), "tests");

        // A Windows path, by its folders alone.
        for (path, layer) in [
            (r"C:\app\src\api\user.py", "api"),
            (r"C:\app\src\service\order.rs", "business"),
            (r"C:\app\src\repository\user.py", "data"),
        ] {
            assert_eq!(analyzer.classify_file_layer(path), layer, "{path}");
        }
    }

    /// The analysis of `files`, (path, content), with their imports as the
    /// parser extracts them.
    #[cfg(all(feature = "lang-python", feature = "lang-javascript"))]
    fn analyze(files: &[(&str, &str)]) -> CrossFileReport {
        let mut contents = HashMap::new();
        let mut imports = HashMap::new();
        for (path, content) in files {
            let (language, grammar) = if path.ends_with(".py") {
                ("python", tree_sitter_python::LANGUAGE)
            } else {
                ("javascript", tree_sitter_javascript::LANGUAGE)
            };
            let mut parser = tree_sitter::Parser::new();
            parser.set_language(&grammar.into()).unwrap();
            let tree = parser.parse(content, None).unwrap();
            imports.insert(
                (*path).to_string(),
                crate::parser::extract_imports(tree.root_node(), content, language),
            );
            contents.insert((*path).to_string(), (*content).to_string());
        }
        let mut indexed: Vec<String> = contents.keys().cloned().collect();
        indexed.sort();
        let analyzer = CrossFileAnalyzer::new();
        let found = analyzer.import_dependencies(&contents, &imports, &indexed);
        analyzer.analyze(&[], &[], &contents, found).unwrap()
    }

    /// Two files that import each other through their folders are a cycle, in
    /// Python and in JavaScript, whatever the imports' form and line, and even
    /// where neither defines a function or a class.
    #[cfg(all(feature = "lang-python", feature = "lang-javascript"))]
    #[test]
    fn relative_imports_in_a_circle_are_found() {
        let report = analyze(&[
            ("/app/pkg/__init__.py", ""),
            (
                "/app/pkg/orders.py",
                "\"\"\"Orders.\"\"\"\nfrom . import config\nfrom .core.db import (\n    connect,\n    close,\n)\n",
            ),
            ("/app/pkg/core/db.py", "\n\nfrom .. import orders\n"),
            ("/app/pkg/config.py", "LIMIT = 3\n"),
            (
                "/app/web/a.js",
                "import {\n  b,\n} from './lib/b.js';\nimport './side';\n// import './gone';\n",
            ),
            ("/app/web/side.js", ""),
            ("/app/web/gone.js", ""),
            ("/app/web/lib/b.js", "export { a } from '../a';\n"),
        ]);
        let mut found: Vec<(&str, &str)> = report
            .dependencies
            .iter()
            .map(|dep| (dep.source_file.as_str(), dep.target_file.as_str()))
            .collect();
        found.sort_unstable();
        assert_eq!(
            found,
            [
                ("/app/pkg/core/db.py", "/app/pkg/orders.py"),
                ("/app/pkg/orders.py", "/app/pkg/config.py"),
                ("/app/pkg/orders.py", "/app/pkg/core/db.py"),
                ("/app/web/a.js", "/app/web/lib/b.js"),
                ("/app/web/a.js", "/app/web/side.js"),
                ("/app/web/lib/b.js", "/app/web/a.js"),
            ]
        );
        let cycles: Vec<(&str, &str)> = report
            .circular_dependencies
            .iter()
            .map(|(from, to)| (from.as_str(), to.as_str()))
            .collect();
        assert_eq!(
            cycles,
            [
                ("/app/pkg/core/db.py", "/app/pkg/orders.py"),
                ("/app/pkg/orders.py", "/app/pkg/core/db.py"),
                ("/app/web/a.js", "/app/web/lib/b.js"),
                ("/app/web/lib/b.js", "/app/web/a.js"),
            ]
        );
    }

    /// Several imports from one file are one dependency on it, stronger the
    /// more the file uses what they bring.
    #[cfg(all(feature = "lang-python", feature = "lang-javascript"))]
    #[test]
    fn a_file_is_depended_on_once_however_often_it_is_imported() {
        let report = analyze(&[
            (
                "/app/main.py",
                "from .db import connect\nfrom .db import close as shut\n\n\
                 connect(1)\nconnect(2)\nshut()\n",
            ),
            ("/app/other.py", "from .db import connect\n"),
            ("/app/db.py", ""),
        ]);
        let [main, other] = report.dependencies.as_slice() else {
            panic!("{:?}", report.dependencies);
        };
        assert_eq!(main.entities, ["close", "connect"]);
        assert_eq!(main.metadata["line_number"], 1);
        assert_eq!(main.metadata["module"], ".db");
        assert!(main.strength > other.strength);
    }

    /// A chain of imports as long as a large codebase does not exhaust the
    /// stack of the worker thread the analysis runs on.
    #[test]
    fn a_long_chain_of_imports_is_followed_to_its_end() {
        const FILES: usize = 50_000;
        let dependencies: Vec<FileDependency> = (0..FILES)
            .map(|file| FileDependency {
                source_file: format!("/app/m{file}.py"),
                target_file: format!("/app/m{}.py", (file + 1) % FILES),
                dependency_type: "import".to_string(),
                strength: 0.5,
                entities: Vec::new(),
                metadata: HashMap::new(),
            })
            .collect();
        let cycle = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || CrossFileAnalyzer::new().detect_circular_dependencies(&dependencies))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(cycle.len(), FILES);
    }

    /// Only the dependencies on a cycle are reported: not one that leads to it
    /// or away from it, nor a second way to the same file.
    #[test]
    fn only_the_dependencies_on_a_cycle_are_circular() {
        let circular = |edges: &[(&str, &str)]| {
            let dependencies: Vec<FileDependency> = edges
                .iter()
                .map(|(from, to)| FileDependency {
                    source_file: (*from).to_string(),
                    target_file: (*to).to_string(),
                    dependency_type: "import".to_string(),
                    strength: 0.5,
                    entities: Vec::new(),
                    metadata: HashMap::new(),
                })
                .collect();
            CrossFileAnalyzer::new()
                .detect_circular_dependencies(&dependencies)
                .iter()
                .map(|(from, to)| format!("{from}{to}"))
                .collect::<Vec<_>>()
        };
        // No cycle: two ways from a to d.
        assert!(circular(&[("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")]).is_empty());
        // a leads to the cycle b-c-d, which leads to e.
        assert_eq!(
            circular(&[("a", "b"), ("b", "c"), ("c", "d"), ("d", "b"), ("d", "e")]),
            ["bc", "cd", "db"]
        );
        // Two cycles through one file, one inside the other's path.
        assert_eq!(
            circular(&[("a", "b"), ("b", "a"), ("b", "c"), ("c", "d"), ("d", "a")]),
            ["ab", "ba", "bc", "cd", "da"]
        );
        // By name, a Python or JavaScript file proves nothing; a Rust one,
        // whose imports name no file, does.
        let named = |source: &str, target: &str| FileDependency {
            source_file: source.to_string(),
            target_file: target.to_string(),
            dependency_type: "entity_reference".to_string(),
            strength: 0.3,
            entities: Vec::new(),
            metadata: HashMap::new(),
        };
        let cycle = |a: &str, b: &str| {
            CrossFileAnalyzer::new()
                .detect_circular_dependencies(&[named(a, b), named(b, a)])
                .len()
        };
        assert_eq!(cycle("/app/a.py", "/app/b.py"), 0);
        assert_eq!(cycle("/app/a.ts", "/app/b.js"), 0);
        assert_eq!(cycle("/app/a.rs", "/app/b.rs"), 2);
        // Two apart.
        assert_eq!(
            circular(&[("a", "b"), ("b", "a"), ("x", "y"), ("y", "x"), ("b", "x")]),
            ["ab", "ba", "xy", "yx"]
        );
    }

    /// Coupling is to files: one both imported and referred to counts once.
    #[test]
    fn coupling_counts_files() {
        let dependency = |target: usize, kind: &str| FileDependency {
            source_file: "/app/main.py".to_string(),
            target_file: format!("/app/m{target}.py"),
            dependency_type: kind.to_string(),
            strength: 0.5,
            entities: Vec::new(),
            metadata: HashMap::new(),
        };
        let coupled = |files: usize| {
            let mut report = CrossFileReport::new();
            for target in 0..files {
                report.add_dependency(dependency(target, "import"));
                report.add_dependency(dependency(target, "entity_reference"));
            }
            let messages: Vec<String> = report
                .to_findings()
                .into_iter()
                .map(|finding| finding.message)
                .collect();
            messages
        };
        assert!(coupled(10).is_empty());
        assert_eq!(
            coupled(11),
            ["High coupling: /app/main.py has 11 dependencies"]
        );
    }
}
