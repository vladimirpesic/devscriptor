//! PHP's names in full. A file says all that takes: the namespace its code is
//! in, and what its `use` statements take from others. `Cart` is
//! `\Shop\Cart` in the namespace `Shop`, `\Till\Cart` after `use Till\Cart`,
//! and never a `Cart` of a third one.
//!
//! What is known by such a name is recorded with its namespace: a type as
//! qualified by it, a function, a constant or a class made or read as
//! [`Taken::Under`] it, and in a [`Chain`] each name as written in full. A
//! name's own definition states the namespace it is in as its fact's owner.

use super::*;
use crate::parser::symbol_table::Taken;
use crate::parser::typing::{FactKind, Step};
use std::collections::HashMap;

/// What a name is of, which decides which `use` statements it may be from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NameOf {
    /// A class, an interface, a trait or an enum.
    Type,
    /// A function.
    Function,
    /// A constant.
    Constant,
}

/// The code from one `namespace` statement to the next.
#[derive(Debug, Default)]
struct Part {
    /// The line it starts on.
    line: u32,
    /// The namespace in full: `\Shop\Orders`, `\` for none.
    name: String,
    /// What `use` calls names of others here, each in full.
    types: HashMap<String, String>,
    functions: HashMap<String, String>,
    constants: HashMap<String, String>,
}

/// The namespaces of a PHP file and what each takes from others.
#[derive(Debug)]
pub(super) struct Namespaces(Vec<Part>);

/// The names PHP has of its own where a type is written, and those its doc
/// comments use besides.
const BUILT_IN: &[&str] = &[
    "array", "bool", "boolean", "callable", "class", "double", "false", "float", "fn", "int",
    "integer", "iterable", "list", "map", "mixed", "never", "null", "number", "numeric", "object",
    "parent", "resource", "scalar", "self", "static", "string", "true", "void",
];

/// `name`, in the namespace `of`.
fn join(of: &str, name: &str) -> String {
    format!("{}\\{name}", of.trim_end_matches('\\'))
}

/// The namespace and the last name of `full`: `\Shop` and `Cart`.
fn split(full: &str) -> (&str, &str) {
    match full.rsplit_once('\\') {
        Some(("", name)) => ("\\", name),
        Some(parts) => parts,
        None => ("\\", full),
    }
}

impl Namespaces {
    /// Read those of `tree`; `None` in another language.
    pub(super) fn read(tree: &Tree, content: &str, language: &str) -> Option<Self> {
        if language != "php" {
            return None;
        }
        let mut read = Self(vec![Part {
            name: "\\".to_string(),
            ..Part::default()
        }]);
        let root = tree.root_node();
        let mut cursor = root.walk();
        for node in root.named_children(&mut cursor) {
            match node.kind() {
                "namespace_definition" => {
                    let name = node
                        .child_by_field_name("name")
                        .map_or("", |name| node_text(name, content));
                    read.0.push(Part {
                        line: start_line(node),
                        name: format!("\\{}", name.trim_matches('\\')),
                        ..Part::default()
                    });
                    if let Some(body) = node.child_by_field_name("body") {
                        let mut cursor = body.walk();
                        for node in body.named_children(&mut cursor) {
                            read.take(node, content);
                        }
                    }
                }
                _ => read.take(node, content),
            }
        }
        Some(read)
    }

    /// Note what the statement `node`, in the last part, takes from other
    /// namespaces, if it is a `use`.
    fn take(&mut self, node: Node, content: &str) {
        if node.kind() != "namespace_use_declaration" {
            return;
        }
        let Some(part) = self.0.last_mut() else {
            return;
        };
        for (name, alias, of) in taken_by(node, content) {
            let taken = match of {
                NameOf::Type => &mut part.types,
                NameOf::Function => &mut part.functions,
                NameOf::Constant => &mut part.constants,
            };
            taken.insert(alias, name);
        }
    }

    /// The part the code on `line` is in.
    fn part(&self, line: u32) -> &Part {
        let at = self.0.partition_point(|part| part.line <= line);
        &self.0[at.saturating_sub(1)]
    }

    /// The namespace the code on `line` is in, in full.
    pub(super) fn at(&self, line: u32) -> &str {
        &self.part(line).name
    }

    /// The name `written` on `line` of something that is `of` this kind, in
    /// full.
    fn full(&self, written: &str, of: NameOf, line: u32) -> String {
        if written.starts_with('\\') {
            return written.to_string();
        }
        let part = self.part(line);
        let Some((first, rest)) = written.split_once('\\') else {
            let taken = match of {
                NameOf::Type => &part.types,
                NameOf::Function => &part.functions,
                NameOf::Constant => &part.constants,
            };
            return taken
                .get(written)
                .cloned()
                .unwrap_or_else(|| join(&part.name, written));
        };
        if first == "namespace" {
            return join(&part.name, rest);
        }
        match part.types.get(first) {
            Some(taken) => join(taken, rest),
            None => join(&part.name, written),
        }
    }

    /// The namespace of `name`, written on `line` after `path`, of something
    /// that is `of` this kind, and what it is called there.
    pub(super) fn named(
        &self,
        name: &str,
        path: Option<&str>,
        of: NameOf,
        line: u32,
    ) -> (String, String) {
        let full = match path {
            Some(path) => self.full(&join(path, name), of, line),
            None => self.full(name, of, line),
        };
        let (namespace, name) = split(&full);
        (namespace.to_string(), name.to_string())
    }

    /// The type `text` writes on `line`, each name in it in full.
    fn type_text(&self, text: &str, line: u32) -> String {
        let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\\' | '$' | '-' | ':');
        let mut full = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(is_part) {
            // The `:` of `callable(Cart): Order`, but not of `array{cart: Cart}`.
            let at = at + rest[at..].len() - rest[at..].trim_start_matches(':').len();
            full.push_str(&rest[..at]);
            rest = &rest[at..];
            let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
            let (name, after) = rest.split_at(end);
            let is_type = !name.is_empty()
                && !name.contains(['$', '-', ':'])
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && !BUILT_IN.contains(&name.to_ascii_lowercase().as_str());
            if is_type {
                full.push_str(&self.full(name, NameOf::Type, line));
            } else {
                full.push_str(name);
            }
            rest = after;
        }
        full.push_str(rest);
        full
    }

    /// `chain`, recorded on `line`, with each name in it in full.
    pub(super) fn chain(&self, chain: Chain, line: u32) -> Chain {
        let steps = chain.0;
        let calls = steps.get(1) == Some(&Step::Call);
        let steps = steps
            .into_iter()
            .map(|step| match step {
                Step::Typed(text) => Step::Typed(self.type_text(&text, line)),
                Step::Or(text) => Step::Or(self.type_text(&text, line)),
                Step::Name(name) | Step::Path(name)
                    if !matches!(name.as_str(), "self" | "static" | "parent")
                        && name != crate::parser::typing::UNTOLD =>
                {
                    let of = if calls {
                        NameOf::Function
                    } else {
                        NameOf::Type
                    };
                    Step::Name(self.full(&name, of, line))
                }
                step => step,
            })
            .collect();
        Chain(steps)
    }

    /// Say `facts`, what a file of these namespaces states of its `entities`,
    /// with every name in full and every definition in its namespace.
    pub(super) fn say(&self, facts: &mut Vec<TypeFact>, entities: &[Entity]) {
        let mut lines: HashMap<&str, u32> = HashMap::new();
        for entity in entities {
            if entity.is_type_definition() || entity_owner(entity).is_none() {
                lines
                    .entry(entity.name())
                    .or_insert_with(|| entity.location().start_line);
            }
        }
        // A function that says nothing of what it gives is one all the same.
        for entity in entities {
            let kind = match entity {
                Entity::Function(function) if function.parent_class.is_none() => FactKind::Function,
                Entity::Constant(constant) if constant.parent_class.is_none() => FactKind::Value,
                _ => continue,
            };
            let is_said = facts.iter().any(|fact| {
                fact.owner.is_none() && fact.kind == kind && fact.name == entity.name()
            });
            if !is_said {
                facts.push(TypeFact {
                    name: entity.name().to_string(),
                    owner: None,
                    kind,
                    gives: String::new(),
                });
            }
        }
        for fact in facts {
            let named = fact.owner.as_deref().unwrap_or(&fact.name);
            let named = named.split('&').next().unwrap_or(named);
            let line = lines.get(named).copied();
            let line = line.unwrap_or_else(|| self.0.last().map_or(0, |part| part.line));
            if let Some(chain) = Chain::decode(&fact.gives) {
                fact.gives = self.chain(chain, line).encode();
            }
            if fact.owner.is_none() && fact.kind != FactKind::Supertype {
                fact.owner = Some(self.at(line).to_string());
            }
        }
    }
}

/// What the `use` statement `node` takes: each name in full, what it is called
/// here, and what it is of.
fn taken_by(node: Node, content: &str) -> Vec<(String, String, NameOf)> {
    let of = |node: Node| {
        node.child_by_field_name("type")
            .map(|kind| match kind.kind() {
                "function" => NameOf::Function,
                "const" => NameOf::Constant,
                _ => NameOf::Type,
            })
    };
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    let prefix = children
        .iter()
        .find(|child| child.kind() == "namespace_name")
        .map_or("", |prefix| node_text(*prefix, content));
    let mut clauses = children;
    if let Some(group) = node.child_by_field_name("body") {
        let mut cursor = group.walk();
        clauses.extend(group.named_children(&mut cursor));
    }
    clauses
        .into_iter()
        .filter(|clause| clause.kind() == "namespace_use_clause")
        .filter_map(|clause| {
            let alias = clause.child_by_field_name("alias");
            let mut cursor = clause.walk();
            let name = clause.named_children(&mut cursor).find(|child| {
                Some(*child) != alias && matches!(child.kind(), "qualified_name" | "name")
            })?;
            let name = node_text(name, content).trim_matches('\\');
            let full = join(&join("", prefix), name);
            let alias = alias.map_or_else(|| split(&full).1, |alias| node_text(alias, content));
            let of = of(clause).or_else(|| of(node)).unwrap_or(NameOf::Type);
            Some((full.clone(), alias.to_string(), of))
        })
        .collect()
}

/// Record each name the `use` statement `node` brings in as a reference of the
/// entity `source_id` to what that is.
pub(super) fn record_taken(source_id: Uuid, node: Node, content: &str, out: &mut Extraction) {
    for (full, _, of) in taken_by(node, content) {
        let (namespace, name) = split(&full);
        out.refs.push(SymbolRef {
            source_id,
            kind: RelationshipType::Uses,
            target_name: name.to_string(),
            qualifier: Some(match of {
                NameOf::Type => namespace.to_string(),
                NameOf::Function | NameOf::Constant => Taken::Under(namespace).to_string(),
            }),
            receiver: None,
            arguments: None,
            given: None,
            line: start_line(node),
        });
    }
}

/// What the PHP call `node`, on nothing, calls — a function, or the type it
/// makes one of — and the path before its name; `None` when that is a value's:
/// `$make()`, `new $class`.
pub(super) fn called<'c>(node: Node, content: &'c str) -> Option<(NameOf, Option<&'c str>)> {
    if let Some(function) = node.child_by_field_name("function") {
        return is_name(function).then(|| (NameOf::Function, path_of(function, content)));
    }
    let mut cursor = node.walk();
    let made = node
        .named_children(&mut cursor)
        .find(|child| is_name(*child))?;
    Some((NameOf::Type, path_of(made, content)))
}

/// Whether `node` is a name, with or without a path.
fn is_name(node: Node) -> bool {
    matches!(node.kind(), "name" | "qualified_name" | "relative_name")
}

/// What the name `node` is qualified with: `\` of `\Cart`.
fn path_of<'c>(node: Node, content: &'c str) -> Option<&'c str> {
    let (path, _) = node_text(node, content).rsplit_once('\\')?;
    Some(if path.is_empty() { "\\" } else { path })
}

/// What the PHP name `node`, the last of what is written, may be of where it is
/// read as a value — a type where a member is read of it or a value is tested
/// to be of it, else a constant — and the path before it. `None` when it is a
/// variable's, or what a call calls.
pub(super) fn read<'c>(node: Node, content: &'c str) -> Option<(NameOf, Option<&'c str>)> {
    let mut whole = node;
    if let Some(parent) = node.parent()
        && matches!(parent.kind(), "qualified_name" | "relative_name")
    {
        whole = parent;
    }
    let parent = whole.parent()?;
    let of = match parent.kind() {
        "variable_name" | "namespace_name" | "named_type" | "object_creation_expression" => {
            return None;
        }
        "function_call_expression" if in_field(whole, "function") => return None,
        "scoped_call_expression" | "scoped_property_access_expression"
            if in_field(whole, "scope") =>
        {
            NameOf::Type
        }
        "class_constant_access_expression" if parent.named_child(0) == Some(whole) => NameOf::Type,
        "binary_expression"
            if parent
                .child_by_field_name("operator")
                .is_some_and(|operator| operator.kind() == "instanceof") =>
        {
            NameOf::Type
        }
        _ => NameOf::Constant,
    };
    Some((of, path_of(whole, content)))
}

#[cfg(all(test, feature = "lang-php"))]
mod tests {
    use super::*;

    fn read(source: &str) -> Namespaces {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
            .expect("the PHP grammar");
        let tree = parser.parse(source, None).expect("a tree");
        Namespaces::read(&tree, source, "php").expect("PHP has namespaces")
    }

    /// A name is of what `use` takes, for its kind, else of the namespace it
    /// is written in.
    #[test]
    fn a_name_is_told_in_full() {
        let names = read(
            "<?php\nnamespace Shop\\Till;\nuse Stock\\Slip as Paper;\nuse Stock;\n\
             use function Stock\\weigh;\nuse const Stock\\MAX;\nuse Desk\\{Pen, Ink as Dye};\n",
        );
        let of = |name: &str, of: NameOf| names.full(name, of, 9);
        for (written, full) in [
            ("Slip", "\\Shop\\Till\\Slip"),
            ("Paper", "\\Stock\\Slip"),
            ("Pen", "\\Desk\\Pen"),
            ("Dye", "\\Desk\\Ink"),
            ("\\Slip", "\\Slip"),
            ("Stock\\Row", "\\Stock\\Row"),
            ("Rows\\Row", "\\Shop\\Till\\Rows\\Row"),
            ("namespace\\Row", "\\Shop\\Till\\Row"),
            // Functions' and constants' names are taken as such.
            ("weigh", "\\Shop\\Till\\weigh"),
        ] {
            assert_eq!(of(written, NameOf::Type), full, "{written}");
        }
        assert_eq!(of("weigh", NameOf::Function), "\\Stock\\weigh");
        assert_eq!(of("Paper", NameOf::Function), "\\Shop\\Till\\Paper");
        assert_eq!(of("MAX", NameOf::Constant), "\\Stock\\MAX");
    }

    /// Each `namespace` has its own, and what is before the first has none.
    #[test]
    fn each_namespace_has_its_own_names() {
        let names = read(
            "<?php\nnamespace A {\n  use C\\X;\n  f();\n}\nnamespace B {\n  f();\n}\n\
             namespace {\n  f();\n}\n",
        );
        let of = |line| names.full("X", NameOf::Type, line);
        assert_eq!(
            [of(1), of(4), of(7), of(10)],
            ["\\X", "\\C\\X", "\\B\\X", "\\X"]
        );
        assert_eq!([names.at(4), names.at(10)], ["\\A", "\\"]);
    }

    /// The types in a type are told in full, what PHP and its doc comments
    /// have of their own is left.
    #[test]
    fn a_type_is_told_in_full() {
        let names = read("<?php\nnamespace Shop;\nuse Stock\\Slip;\n");
        for (written, full) in [
            ("?Slip", "?\\Stock\\Slip"),
            ("Slip|Row|null", "\\Stock\\Slip|\\Shop\\Row|null"),
            ("array<int, Row>", "array<int, \\Shop\\Row>"),
            ("class-string<Slip>", "class-string<\\Stock\\Slip>"),
            (
                "callable(Slip): Row",
                "callable(\\Stock\\Slip): \\Shop\\Row",
            ),
            ("array{row: Row}", "array{row: \\Shop\\Row}"),
            ("self", "self"),
            ("$this", "$this"),
        ] {
            assert_eq!(names.type_text(written, 5), full);
        }
    }
}
