//! The type hierarchy: what a type extends and implements, in each language's
//! syntax, and SQL's foreign keys.

use super::*;
use crate::parser::typing::{ANY_TYPE, Chain, FactKind, TypeFact};

/// Extract inheritance (`inherits`) and interface-conformance (`implements`)
/// relationships from a class/struct/interface node, across all supported
/// grammars. Whether an edge is `Inherits` or `Implements` is decided by
/// resolving the supertype entity: an interface/trait/protocol parent yields
/// `Implements`, anything else yields `Inherits`. This keeps Kotlin/Swift `:`
/// (which serve both roles) correct without grammar-specific guessing. A type
/// in an `implements` list is implemented whatever its kind: Dart and
/// TypeScript let a class implement a class.
pub(super) fn extract_class_hierarchy_relationships(
    node: Node,
    content: &str,
    names: &LocalNames,
    out: &mut Extraction,
) {
    // An F# type keeps its name in its `type_name`; an Objective-C class and
    // a GraphQL type in their first identifier or `name`, with no field.
    let class_name = node
        .child_by_field_name("name")
        .or_else(|| {
            let mut cursor = node.walk();
            node.children(&mut cursor)
                .find(|child| child.kind() == "type_name")?
                .child_by_field_name("type_name")
        })
        .or_else(|| {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .find(|child| matches!(child.kind(), "identifier" | "name"))
        })
        .map(|n| node_text(n, content).to_string())
        .unwrap_or_default();
    if class_name.is_empty() {
        return;
    }
    let supertypes = collect_supertypes(node, content);
    // An extension of another file's type says what that one is as well.
    let extended = last_segment(&class_name);
    out.facts.extend(
        supertypes
            .iter()
            .filter_map(|supertype| supertype_fact(extended, &supertype.written)),
    );
    // The class this node declares, not another one of the same name.
    let Some(class) = names.defined_at(&class_name, start_line(node)) else {
        return;
    };
    for supertype in supertypes {
        if is_linked_supertype(&class_name, &supertype.name) {
            out.refs.push(SymbolRef {
                source_id: class.id(),
                kind: supertype_kind(supertype.implemented),
                target_name: supertype.name.clone(),
                qualifier: None,
                receiver: None,
                arguments: None,
                line: start_line(node),
            });
        }
        out.relationships.extend(build_hierarchy_rels(
            (std::slice::from_ref(&class), 1),
            &class_name,
            &supertype.name,
            supertype.implemented,
            names,
        ));
    }
}

/// Rust `impl Trait for Type` → `Type implements Trait`. `impl_item` is not a
/// class node, so it is dispatched separately. Inherent impls (`impl Type {}`,
/// no `trait` field) yield no relationship.
pub(super) fn extract_rust_impl_relationship<'a>(
    node: Node<'a>,
    content: &str,
    names: &LocalNames<'a>,
    out: &mut Extraction,
) {
    let (Some(trait_node), Some(type_node)) = (
        node.child_by_field_name("trait"),
        node.child_by_field_name("type"),
    ) else {
        return;
    };
    let trait_name = base_type_name(trait_node, content);
    let type_name = base_type_name(type_node, content);
    // `impl<T: Shape> Report for T` makes a `Report` of any type.
    let is_any = names
        .bindings
        .type_parameter(node_text(type_node, content).trim(), type_node.start_byte())
        .is_some();
    let implementor = if is_any { ANY_TYPE } else { &type_name };
    out.facts
        .extend(supertype_fact(implementor, node_text(trait_node, content)));
    // The implementing type is defined in this file, or the impl names no
    // entity of it.
    let implementors = names.type_candidates(&type_name);
    if is_linked_supertype(&type_name, &trait_name) {
        out.refs
            .extend(implementors.0.iter().map(|implementor| SymbolRef {
                source_id: implementor.id(),
                kind: RelationshipType::Implements,
                target_name: trait_name.clone(),
                qualifier: None,
                receiver: None,
                arguments: None,
                line: start_line(node),
            }));
    }
    // Each implementor is a reference of its own, resolved on its own.
    for implementor in implementors.0 {
        out.relationships.extend(build_hierarchy_rels(
            (std::slice::from_ref(implementor), 1),
            &type_name,
            &trait_name,
            true,
            names,
        ));
    }
}

/// That the type `name` is also of the type `supertype` writes.
fn supertype_fact(name: &str, supertype: &str) -> Option<TypeFact> {
    Some(TypeFact {
        name: name.to_string(),
        owner: None,
        kind: FactKind::Supertype,
        gives: Chain::typed(supertype)?.encode(),
    })
}

/// SQL foreign keys. A `create_table` whose columns, or whose own constraints,
/// carry `REFERENCES other_table(...)` yields a `uses` relationship from this table to
/// each referenced table. Both the owning table name and each referenced name
/// are wrapped as `object_reference → name: identifier`.
pub(super) fn extract_sql_fk_relationships(
    node: Node,
    content: &str,
    names: &LocalNames,
    out: &mut Extraction,
) {
    let Some(table) = sql_object_ref_name(node, content) else {
        return;
    };
    // The table this statement creates, not another one of the same name.
    let Some(source) = names.defined_at(&table, start_line(node)) else {
        return;
    };
    let mut cursor = node.walk();
    for defs in node.children(&mut cursor) {
        if defs.kind() != "column_definitions" {
            continue;
        }
        let mut dc = defs.walk();
        // A column's, and the table's own: `FOREIGN KEY (id) REFERENCES …`.
        let mut keys = Vec::new();
        for part in defs.children(&mut dc) {
            match part.kind() {
                "column_definition" | "constraint" => keys.push(part),
                "constraints" => {
                    let mut constraints = part.walk();
                    keys.extend(
                        part.children(&mut constraints)
                            .filter(|constraint| constraint.kind() == "constraint"),
                    );
                }
                _ => {}
            }
        }
        for col in keys {
            // A referenced table is the `object_reference` following `REFERENCES`.
            let mut seen_ref = false;
            let mut cc = col.walk();
            for part in col.children(&mut cc) {
                match part.kind() {
                    "keyword_references" => seen_ref = true,
                    "object_reference" if seen_ref => {
                        seen_ref = false;
                        if let Some(target) = sql_object_ref_name(part, content) {
                            if target != table {
                                out.refs.push(SymbolRef {
                                    source_id: source.id(),
                                    kind: RelationshipType::Uses,
                                    target_name: target.clone(),
                                    qualifier: None,
                                    receiver: None,
                                    arguments: None,
                                    line: start_line(part),
                                });
                            }
                            out.relationships
                                .extend(build_uses_rels(source, &table, &target, names));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Name of a SQL `object_reference` — its `name` field identifier. When given a
/// wrapper node (e.g. `create_table`), returns the name of its first
/// `object_reference` child (the table/view being defined).
pub(super) fn sql_object_ref_name(node: Node, content: &str) -> Option<String> {
    let target = if node.kind() == "object_reference" {
        node
    } else {
        let mut cursor = node.walk();
        node.children(&mut cursor)
            .find(|c| c.kind() == "object_reference")?
    };
    let name = target.child_by_field_name("name")?;
    let s = node_text(name, content).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// `uses` relationships from `source`, named `from`, to the definitions of
/// `to` in this file, its type definitions when it has any, one per
/// definition (see [`LocalNames::type_candidates`]);
/// none to `source` itself.
pub(super) fn build_uses_rels(
    source: &Entity,
    from: &str,
    to: &str,
    names: &LocalNames,
) -> Vec<Relationship> {
    // A name a table uses, like any `uses` reference, prefers type
    // definitions: what resolving the reference across files does too.
    let (targets, candidates) = names.type_candidates(to);
    let now = OffsetDateTime::now_utc();
    targets
        .iter()
        .filter(|target| target.id() != source.id())
        .map(|target| {
            let mut relationship = Relationship {
                id: Uuid::new_v4(),
                source_id: source.id(),
                target_id: target.id(),
                relationship_type: RelationshipType::Uses,
                metadata: Some(serde_json::json!({ "from": from, "to": to })),
                created_at: now,
            };
            relationship.mark_ambiguous(candidates);
            relationship
        })
        .collect()
}

/// Whether a type `child_name` naming `parent_name` as a supertype is linked
/// to it: not for an empty name, nor for the universal roots every class
/// would otherwise point at (`object`, `Object`, `Exception`, `Any`,
/// `AnyObject`).
pub(super) fn is_linked_supertype(child_name: &str, parent_name: &str) -> bool {
    !parent_name.is_empty()
        && !child_name.is_empty()
        && !matches!(
            parent_name,
            "object" | "Object" | "Exception" | "Any" | "AnyObject"
        )
}

/// The kind of a supertype reference: `Implements` in an `implements` list,
/// else `Inherits`, which yields `Implements` when the supertype resolves to
/// an interface, trait or protocol.
pub(super) fn supertype_kind(implemented: bool) -> RelationshipType {
    if implemented {
        RelationshipType::Implements
    } else {
        RelationshipType::Inherits
    }
}

/// What a type that names `parent` where it extends does to it: a class,
/// struct or enum implements an interface or trait, and inherits anything
/// else; an interface or trait inherits what it extends, interfaces included.
pub(crate) fn extended_kind(child: &str, parent: &str) -> RelationshipType {
    let is_interface = |kind: &str| matches!(kind, "interface" | "trait");
    if is_interface(parent) && !is_interface(child) {
        RelationshipType::Implements
    } else {
        RelationshipType::Inherits
    }
}

/// Resolve a supertype `parent_name` named by the type `child_name` to
/// relationships, choosing `Implements` when the parent is an
/// interface/trait/protocol and `Inherits` otherwise: one per pair of the
/// `children` (definitions of the child, with how many the file has) and the
/// parent's definitions in this file (see [`LocalNames::type_candidates`]).
/// None for unknown/self/`Object` parents.
pub(super) fn build_hierarchy_rels(
    children: (&[&Entity], usize),
    child_name: &str,
    parent_name: &str,
    implemented: bool,
    names: &LocalNames,
) -> Vec<Relationship> {
    if !is_linked_supertype(child_name, parent_name) {
        return Vec::new();
    }
    let (children, child_candidates) = children;
    let (parents, parent_candidates) = names.type_candidates(parent_name);
    let now = OffsetDateTime::now_utc();
    let mut rels = Vec::new();
    for child in children {
        for parent in parents {
            if parent.id() == child.id() {
                continue; // never emit a self-referential edge
            }
            let relationship_type = if implemented {
                RelationshipType::Implements
            } else {
                extended_kind(child.entity_type(), parent.entity_type())
            };
            let mut relationship = Relationship {
                id: Uuid::new_v4(),
                source_id: child.id(),
                target_id: parent.id(),
                relationship_type,
                metadata: Some(serde_json::json!({ "child": child_name, "parent": parent_name })),
                created_at: now,
            };
            relationship.mark_ambiguous(child_candidates * parent_candidates);
            rels.push(relationship);
        }
    }
    rels
}

/// A supertype a class names, and whether it is named in an `implements` list.
pub(crate) struct Supertype {
    /// Its name, its last segment without type arguments.
    pub(crate) name: String,
    /// It as written, from its last segment: `Repository<Order>`.
    pub(crate) written: String,
    /// Whether it is named in an `implements` list rather than extended.
    pub(crate) implemented: bool,
}

/// Collect supertype names from a class-like node across grammars, handling the
/// different shapes each tree-sitter grammar uses for `extends`/`implements`/`:`.
pub(crate) fn collect_supertypes(class_node: Node, content: &str) -> Vec<Supertype> {
    let mut out = Vec::new();
    // An Objective-C class names its superclass in a field of its own.
    if class_node.kind() == "class_interface"
        && let Some(superclass) = class_node.child_by_field_name("superclass")
    {
        push_supertypes(superclass, content, false, &mut out);
    }
    if matches!(
        class_node.kind(),
        "class_block" | "structure_block" | "interface_block"
    ) {
        let heritage = crate::parser::vb_source::heritage(node_text(class_node, content));
        out.extend(heritage.map(|(name, implemented)| Supertype {
            name: name.to_string(),
            written: name.to_string(),
            implemented,
        }));
    }
    let mut cursor = class_node.walk();
    let children: Vec<Node> = class_node.children(&mut cursor).collect();
    for child in children {
        match child.kind() {
            // A Java or TypeScript interface's `extends`.
            "extends_interfaces" | "extends_type_clause" => {
                push_supertypes(child, content, false, &mut out);
            }
            // Java `super_interfaces`, TS and VB `implements_clause`, Dart
            // `interfaces`, PHP `class_interface_clause`, GraphQL
            // `implements_interfaces`, an Objective-C class's protocols: the
            // `implements` lists.
            "super_interfaces"
            | "implements_clause"
            | "interfaces"
            | "class_interface_clause"
            | "implements_interfaces" => push_supertypes(child, content, true, &mut out),
            "parameterized_arguments" if class_node.kind() == "class_interface" => {
                push_supertypes(child, content, true, &mut out);
            }
            // Java, Dart and Ruby `superclass` (Dart's with its `mixins`); PHP
            // `base_clause`; C++ `base_class_clause`; C# `base_list`; VB
            // `inherits_clause`; Swift `inheritance_specifier`/
            // `type_inheritance_clause`; grammars that expose `extends_clause`
            // directly. Where a list does not say which it names, the type
            // named decides between `inherits` and `implements`.
            "superclass"
            | "base_clause"
            | "base_class_clause"
            | "base_list"
            | "inherits_clause"
            | "extends_clause"
            | "inheritance_specifier"
            | "type_inheritance_clause" => push_supertypes(child, content, false, &mut out),
            // JS/TS nest extends/implements inside `class_heritage`.
            "class_heritage" => {
                let mut c2 = child.walk();
                for h in child.children(&mut c2) {
                    push_supertypes(h, content, h.kind() == "implements_clause", &mut out);
                }
            }
            // Kotlin `class X : Super(args), Iface` — under delegation specifiers.
            "delegation_specifiers" | "delegation_specifier" => {
                push_supertypes(child, content, false, &mut out);
            }
            // PHP's `use Loggable;` and Ruby's `include Loggable` among the
            // members: a trait's or a module's become the type's own.
            "declaration_list" | "enum_declaration_list" | "body_statement" => {
                let mut c2 = child.walk();
                for member in child.children(&mut c2) {
                    let mixed_in = match member.kind() {
                        "use_declaration" => Some(member),
                        "call" => member.child_by_field_name("arguments").filter(|_| {
                            member.child_by_field_name("receiver").is_none()
                                && member.child_by_field_name("method").is_some_and(|method| {
                                    matches!(
                                        node_text(method, content),
                                        "include" | "extend" | "prepend"
                                    )
                                })
                        }),
                        _ => None,
                    };
                    let Some(mixed_in) = mixed_in else { continue };
                    let mut names = mixed_in.walk();
                    for name in mixed_in.named_children(&mut names) {
                        if matches!(
                            name.kind(),
                            "name" | "qualified_name" | "constant" | "scope_resolution"
                        ) {
                            push_supertypes(name, content, false, &mut out);
                        }
                    }
                }
            }
            // F# `inherit Base(args)`, and `interface IFoo with …` among the
            // type's members: the type each names, not its arguments or members.
            "class_inherits_decl" => push_fsharp_supertype(child, content, false, &mut out),
            "type_extension_elements" => {
                let mut c2 = child.walk();
                for element in child.children(&mut c2) {
                    if element.kind() == "interface_implementation" {
                        push_fsharp_supertype(element, content, true, &mut out);
                    }
                }
            }
            // Python `class X(Base1, Base2)` — an `argument_list` of the bases
            // (direct child of the class, unlike a nested constructor arg-list).
            "argument_list" | "superclasses" => {
                let mut c2 = child.walk();
                for a in child.children(&mut c2) {
                    // `Repository[Order]` is a `Repository`.
                    let base = match a.kind() {
                        "subscript" => a.child_by_field_name("value").unwrap_or(a),
                        _ => a,
                    };
                    let name = node_text(base, content).trim();
                    if matches!(base.kind(), "identifier" | "attribute" | "dotted_name")
                        && !name.is_empty()
                        && !matches!(last_segment(name), "Generic" | "Protocol" if a != base)
                    {
                        out.push(Supertype {
                            name: name.to_string(),
                            written: node_text(a, content).trim().to_string(),
                            implemented: false,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The supertype an F# `inherit` or `interface … with` names: its type, the
/// first part of it whose kind is a type.
pub(super) fn push_fsharp_supertype(
    clause: Node,
    content: &str,
    implemented: bool,
    out: &mut Vec<Supertype>,
) {
    let mut cursor = clause.walk();
    let Some(ty) = clause
        .named_children(&mut cursor)
        .find(|part| part.kind().ends_with("_type"))
    else {
        return;
    };
    let name = base_type_name(ty, content);
    if !name.is_empty() {
        out.push(Supertype {
            name,
            written: node_text(ty, content).trim().to_string(),
            implemented,
        });
    }
}

/// The supertypes a heritage clause names.
pub(super) fn push_supertypes(
    clause: Node,
    content: &str,
    implemented: bool,
    out: &mut Vec<Supertype>,
) {
    let mut names = Vec::new();
    collect_type_names(clause, content, &mut names);
    out.extend(names.into_iter().map(|named| {
        let name = node_text(named, content).trim();
        Supertype {
            name: name.to_string(),
            written: format!("{name}{}", type_arguments_at(content, named.end_byte())),
            implemented,
        }
    }));
}

/// The type arguments written at the byte `at`, right after a type's name:
/// `<Order>`, `[Order]`, or nothing.
fn type_arguments_at(content: &str, at: usize) -> &str {
    /// Longer ones are no arguments of a type.
    const MAX_LEN: usize = 200;
    let rest = content.get(at..).unwrap_or_default();
    if !rest.starts_with(['<', '[']) {
        return "";
    }
    let mut depth = 0usize;
    for (end, c) in rest.char_indices().take(MAX_LEN) {
        match c {
            '<' | '[' => depth += 1,
            '>' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return &rest[..=end];
                }
            }
            _ => {}
        }
    }
    ""
}

/// Recursively collect type-name leaves from a heritage clause, skipping value
/// and type-argument subtrees so constructor call arguments (Kotlin
/// `: Super(x)`) and generic parameters are not mistaken for supertypes.
pub(super) fn collect_type_names<'t>(node: Node<'t>, content: &str, out: &mut Vec<Node<'t>>) {
    match node.kind() {
        "value_arguments"
        | "arguments"
        | "argument_list"
        | "tuple_type_arguments"
        | "type_arguments"
        | "type_parameters"
        | "type_argument_list"
        | "template_argument_list"
        | "generic_arguments" => {}
        // A qualified name — `App\Base`, `Shop::Base`, `com.shop.Base` —
        // names the type its last segment does.
        "qualified_name"
        | "qualified_identifier"
        | "scope_resolution"
        | "scoped_type_identifier"
        | "scoped_identifier"
        | "relative_name" => {
            let last = node
                .child_by_field_name("name")
                .or_else(|| node.named_child(node.named_child_count().saturating_sub(1) as u32));
            if let Some(last) = last {
                collect_type_names(last, content, out);
            }
        }
        // As do those a grammar gives no name: Kotlin's `shop.Base`, Swift's
        // `Shop.Base`, Scala's, Solidity's; and `React.Component`.
        "user_type"
        | "stable_type_identifier"
        | "user_defined_type"
        | "nested_type_identifier"
        | "member_expression" => {
            let mut cursor = node.walk();
            let last = node
                .named_children(&mut cursor)
                .filter(|part| part.kind().ends_with("identifier"))
                .last();
            match last {
                Some(last) => {
                    if !node_text(last, content).trim().is_empty() {
                        out.push(last);
                    }
                }
                None => {
                    let mut cursor = node.walk();
                    for child in node.children(&mut cursor) {
                        collect_type_names(child, content, out);
                    }
                }
            }
        }
        // PHP's and GraphQL's names are `name`s, Ruby's `constant`s.
        "type_identifier" | "identifier" | "name" | "constant" => {
            if !node_text(node, content).trim().is_empty() {
                out.push(node);
            }
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                collect_type_names(child, content, out);
            }
        }
    }
}

/// First type-name leaf under a node (e.g. the base of a generic/scoped type).
pub(crate) fn base_type_name(node: Node, content: &str) -> String {
    let mut names = Vec::new();
    collect_type_names(node, content, &mut names);
    names
        .first()
        .map(|name| node_text(*name, content).trim().to_string())
        .unwrap_or_default()
}
