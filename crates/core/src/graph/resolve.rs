//! Edges derived from stored references, resolved from the database alone.
//!
//! A reference (`symbol_refs`) names what its source entity calls, uses or
//! extends. Resolving it against the entities of that name and the imports of
//! the source's file (`file_imports`) yields its forward edges, and each forward
//! edge brings its reverse row. An edge records the lines of the references it
//! was resolved from (`"lines"`): a caller that calls a function twice makes
//! one `calls` edge, on both lines. Deriving the edges of a set of sources
//! again replaces exactly the edges derived from them, whatever else changed in
//! the index since they were made.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use time::OffsetDateTime;
use uuid::Uuid;

use crate::database::{Database, StoredRef};
use crate::entities::{EntityId, Relationship, RelationshipType, SymbolRef};
use crate::error::Result;
use crate::graph::places::Places;
use crate::graph::typing::{Facts, FileId, Receiver, Types, is_parameter, path_key};
use crate::parser::SymbolEntry;
use crate::parser::cross_file::{
    SymbolResolution, is_common_builtin, is_global, is_standard_macro,
};
use crate::parser::relationship_extraction::generate_reverse_relationships;
use crate::parser::symbol_table::{CallScope, MACRO, SymbolTable, calls_own_members, last_segment};
use crate::parser::typing::{ANY_TYPE, Chain};

/// How many sources [`rebuild_edges_for_sources`] derives per transaction.
const CHUNK: usize = 4096;

/// How many references [`rebuild_edges_for_sources`] resolves before it
/// writes their edges: the edges of a group are held in memory until written.
const REFS_PER_WRITE: usize = 32_768;

/// How many definitions and type facts [`rebuild_edges_for_sources`] keeps
/// from one chunk to the next before it starts over. The chunks of one project name many of the
/// same definitions (`build`, `new`, `toString`, …), which would otherwise be
/// read again for every chunk; this bounds what is kept.
const KEPT_DEFINITIONS: usize = 500_000;

/// The entity a reference is made in, as resolution sees it.
#[derive(Debug, Clone, Copy)]
pub struct RefSource<'a> {
    /// The entity's id.
    pub id: EntityId,
    /// Its name, which the edges to its supertypes record (`child`); not
    /// needed for any other reference.
    pub name: Option<&'a str>,
    /// Its kind (`class`, `interface`, …), which decides whether a supertype
    /// it names is one it extends or one it implements; not needed for any
    /// other reference.
    pub kind: Option<&'a str>,
    /// The file it is defined in, as stored.
    pub file_path: &'a Path,
    /// That file's language.
    pub language: &'a str,
    /// The type it is a member of, which a `self` or `this` call names.
    pub owner: Option<&'a str>,
}

/// The forward relationships `reference`, made in `source`, resolves to in
/// `table`: one per definition ranked best, at most `fanout`, each on the
/// reference's line (`"lines"`) and marked ambiguous when several tie (see
/// [`SymbolTable::resolve_symbol`]). `member` is what the type of its receiver
/// says of it ([`resolve_member`]), where that is known.
///
/// A call resolves across files only when `cross_file_calls`; otherwise, and
/// when it calls a common built-in name (`print`, `len`, `log`, …) the file
/// does not import, it links only a definition in the caller's own file. Type uses and supertypes
/// prefer type definitions; a supertype named where a class extends
/// (`Inherits`) yields `Implements` when it resolves to an interface or trait
/// and the class is none ([`extended_kind`]). A reference never links its own
/// source.
///
/// [`extended_kind`]: crate::parser::relationship_extraction::extended_kind
#[must_use]
fn resolve_reference(
    table: &SymbolTable,
    source: &RefSource<'_>,
    reference: &SymbolRef,
    member: Option<SymbolResolution>,
    cross_file_calls: bool,
    fanout: usize,
) -> Vec<Relationship> {
    let name = reference.target_name.as_str();
    let (resolution, metadata) = match (reference.kind, member) {
        (RelationshipType::Calls, Some(member)) => {
            (member, serde_json::json!({ "called_name": name }))
        }
        (RelationshipType::References, Some(member)) => {
            (member, serde_json::json!({ "used_name": name }))
        }
        (kind, _) => resolve_named(table, source, reference, kind, cross_file_calls, fanout),
    };
    let mut metadata = metadata;
    metadata["lines"] = serde_json::json!([reference.line]);
    let now = OffsetDateTime::now_utc();
    resolution
        .entity_ids()
        .iter()
        .filter(|&&target_id| target_id != source.id)
        .map(|&target_id| {
            let relationship_type = match reference.kind {
                RelationshipType::Inherits => {
                    let kind = |id| table.get_by_id(id).map(|e| e.entity_type.as_str());
                    crate::parser::relationship_extraction::extended_kind(
                        source.kind.or_else(|| kind(source.id)).unwrap_or_default(),
                        kind(target_id).unwrap_or_default(),
                    )
                }
                kind => kind,
            };
            let mut relationship = Relationship {
                id: Uuid::new_v4(),
                source_id: source.id,
                target_id,
                relationship_type,
                metadata: Some(metadata.clone()),
                created_at: now,
            };
            relationship.mark_ambiguous(resolution.candidates());
            relationship
        })
        .collect()
}

/// The definitions `reference` may be of by its name, what it is written on
/// and what its file imports, and the metadata of an edge to one.
fn resolve_named(
    table: &SymbolTable,
    source: &RefSource<'_>,
    reference: &SymbolRef,
    kind: RelationshipType,
    cross_file_calls: bool,
    fanout: usize,
) -> (SymbolResolution, serde_json::Value) {
    let name = reference.target_name.as_str();
    let file = source.file_path;
    match kind {
        RelationshipType::Calls => {
            // A name a built-in of the caller's language has (`print`, `fmt`) is
            // the built-in, unless the file imports a definition of it. Go's
            // `new` is no Rust built-in: read for every language, it made a
            // Rust `Order::new()` a call no other file could answer.
            let is_macro = reference.qualifier.as_deref() == Some(MACRO);
            let builtin = ((is_macro && is_standard_macro(name))
                || is_common_builtin(name, source.language)
                || (reference.qualifier.is_none() && is_global(name, source.language)))
                && !table.imports_name(file, name);
            // A qualified call is of a member of the type its qualifier names,
            // and one through a path of nothing else.
            let scope = scope_of(source, reference);
            let resolution = if !cross_file_calls || builtin {
                table.resolve_local(
                    name,
                    scope,
                    file,
                    source.language,
                    reference.arguments,
                    fanout,
                )
            } else {
                table.resolve_call_in(
                    name,
                    scope,
                    file,
                    source.language,
                    reference.arguments,
                    fanout,
                )
            };
            (resolution, serde_json::json!({ "called_name": name }))
        }
        RelationshipType::Uses => (
            table.resolve_type_in(name, file, source.language, fanout),
            serde_json::json!({ "type_reference": name }),
        ),
        RelationshipType::Inherits | RelationshipType::Implements => (
            table.resolve_type_in(name, file, source.language, fanout),
            serde_json::json!({ "child": source.name, "parent": name }),
        ),
        // A name used as a value — a constant or property read
        // (`ReeferLimits.MAX_CELSIUS`), a function passed
        // (`HandleFunc("/x", handleCheckout)`): only a constant or a function
        // is one, a member of the type its qualifier names first.
        RelationshipType::References => {
            let scope = scope_of(source, reference);
            (
                table.resolve_value_in(name, scope, file, source.language, fanout),
                serde_json::json!({ "used_name": name }),
            )
        }
        _ => (SymbolResolution::Unresolved, serde_json::Value::Null),
    }
}

/// What `reference`'s qualifier says of the definitions it may name.
fn scope_of<'a>(source: &RefSource<'a>, reference: &'a SymbolRef) -> CallScope<'a> {
    let receiver = reference.receiver.as_deref().and_then(Chain::decode);
    CallScope::of(
        reference.qualifier.as_deref(),
        source.owner,
        &reference.target_name,
        source.language,
    )
    .on(receiver.as_ref())
}

/// The members of the types its receiver is of that `reference` may name: the
/// nearest type's that has one. `None` when the receiver is of no type known,
/// and only its name can tell. A type known to have no such member, nor any
/// it extends, leaves the reference unresolved: it is of code outside the
/// index, or of what no definition writes.
fn resolve_member(
    table: &SymbolTable,
    types: &Types<'_>,
    source: &RefSource<'_>,
    reference: &SymbolRef,
    receiver: &Receiver,
    cross_file_calls: bool,
    fanout: usize,
) -> Option<SymbolResolution> {
    let name = reference.target_name.as_str();
    let is_value = reference.kind == RelationshipType::References;
    // What a name bound in the function itself is called through: no
    // definition's name.
    let is_own = reference.qualifier.is_none();
    if is_own && reference.receiver.is_some() {
        return Some(SymbolResolution::Unresolved);
    }
    let fits = |entry: &SymbolEntry| {
        (cross_file_calls || entry.file_path == source.file_path)
            && (!is_value || matches!(entry.entity_type.as_str(), "function" | "constant"))
    };
    let of = match receiver {
        Receiver::Unknown => return None,
        Receiver::Module(module, file) => {
            return table.resolve_in_module(
                name,
                source.file_path,
                source.language,
                |entry| {
                    fits(entry)
                        .then(|| types.holds(module, *file, &entry.file_path))
                        .flatten()
                },
                reference.arguments,
                fanout,
            );
        }
        Receiver::Outside => &[][..],
        Receiver::Of(of) => of.as_slice(),
    };
    let member_of = |owner: &str, near: &Path, fits: &dyn Fn(&SymbolEntry) -> bool| {
        table.resolve_member(
            name,
            owner,
            near,
            source.language,
            fits,
            reference.arguments,
            fanout,
        )
    };
    // One that takes as many arguments as the call gives, in any of the types,
    // before one that does not: `SetToken(token, value)` is the base type's,
    // where the type itself has a `SetToken(token)`. What a type outside the
    // project has is not told, so there one that does not is no candidate.
    let takes = |entry: &SymbolEntry| match (entry.arity, reference.arguments) {
        (Some(arity), Some(arguments)) => arity.takes(arguments),
        _ => true,
    };
    let passes: &[bool] = match reference.arguments {
        None => &[false],
        Some(_) if of.iter().any(|ty| ty.home.is_none()) => &[true],
        Some(_) => &[true, false],
    };
    for &strictly in passes {
        let fits = |entry: &SymbolEntry| fits(entry) && (!strictly || takes(entry));
        // Dart's `Cart.empty()`, a constructor, is known by its whole name.
        if let [ty, ..] = of
            && source.language == "dart"
            && let Some(home) = ty.home
            && let Some(constructor) = table.resolve_member(
                &format!("{}.{name}", ty.name),
                &ty.name,
                types.path(home),
                source.language,
                fits,
                reference.arguments,
                fanout,
            )
        {
            return Some(constructor);
        }
        for ty in of {
            let near = ty.home.map_or(source.file_path, |home| types.path(home));
            let found = member_of(&ty.name, near, &|entry| {
                fits(entry) && types.may_extend(ty, &entry.file_path, &entry.language)
            });
            if found.is_some() {
                return found;
            }
        }
        // A name of its own type's or of anything else.
        if is_own {
            continue;
        }
        for (owner, file) in types.extensions(name, of) {
            let file = types.path(file);
            let found = member_of(&owner, file, &|entry| {
                fits(entry) && entry.file_path == file
            });
            if found.is_some() {
                return found;
            }
        }
        // `fun <T> T.logged()` is a member of any type.
        if let Some(owner) = table
            .owners_of(name)
            .find(|owner| is_parameter(owner, source.language))
        {
            return member_of(owner, source.file_path, &fits);
        }
    }
    // A field, which no definition is recorded for: the name is its own type's
    // whatever else has it. Java calls no field.
    if is_own && (is_value || source.language != "java") && types.is_field(name, of) {
        return Some(SymbolResolution::Unresolved);
    }
    // One of the types extends another of the project's that no file defines
    // under its name: that may have the member.
    if is_own || of.iter().any(|ty| ty.is_lost) {
        return None;
    }
    Some(SymbolResolution::Unresolved)
}

/// What [`rebuild_edges_for_sources`] resolves references against, and how.
#[derive(Debug, Clone, Copy)]
pub struct Resolution<'a> {
    /// The scan root: only entities stored under it are definitions a
    /// reference resolves to, as in a scan of it. The database may hold
    /// other projects, and a reference in this one must not link into them.
    pub root: &'a Path,
    /// Whether calls resolve across files (`CrossFileMode::Deep`); otherwise
    /// a call links only a definition in its own file.
    pub cross_file_calls: bool,
    /// How many of several equally ranked definitions a reference is linked
    /// to, at least one.
    pub fanout: usize,
}

/// Derive the edges of `source_ids` again from their stored references,
/// resolved against the entities and imports in the database with the
/// ranking of [`resolve_reference`].
///
/// The forward edges of each source, but for the nesting of members in their
/// types (`has_method`, `method_of`, which come from the file), and the
/// reverse rows of those, are replaced; a source with no references keeps
/// none. Sources are taken a chunk at a time, and a chunk's edges are written
/// in groups of sources with a bounded number of references, one transaction
/// each, which replaces every edge of its sources. The definitions and imports
/// read for a chunk are kept for the next ones, up to 500,000 definitions.
/// Returns the rows inserted and, of those, how many join entities of
/// different files.
///
/// # Errors
/// Returns an error if a database read or write fails.
pub async fn rebuild_edges_for_sources(
    db: &Database,
    source_ids: &[EntityId],
    resolution: Resolution<'_>,
) -> Result<(usize, usize)> {
    derive_edges(db, source_ids, resolution, Write::Replace).await
}

/// [`rebuild_edges_for_sources`] for entities just stored, which have no
/// edges derived from their references yet, nor reverse rows of those: the
/// edges are only inserted, with nothing to look up and delete first. A fresh
/// index derives its edges this way.
///
/// # Errors
/// Returns an error if a database read or write fails.
pub async fn derive_edges_for_new_sources(
    db: &Database,
    source_ids: &[EntityId],
    resolution: Resolution<'_>,
) -> Result<(usize, usize)> {
    derive_edges(db, source_ids, resolution, Write::Insert).await
}

/// How [`derive_edges`] stores a chunk's edges.
#[derive(Debug, Clone, Copy)]
enum Write {
    /// In place of the sources' derived edges.
    Replace,
    /// Next to nothing: the sources have none yet.
    Insert,
}

/// [`rebuild_edges_for_sources`] and [`derive_edges_for_new_sources`].
async fn derive_edges(
    db: &Database,
    source_ids: &[EntityId],
    resolution: Resolution<'_>,
    write: Write,
) -> Result<(usize, usize)> {
    let (mut inserted, mut cross_file) = (0, 0);
    // The definitions of every name read so far, and the imports of every
    // file: all a name has under the root, or all a file has.
    let mut table = SymbolTable::new();
    let mut names_read: HashSet<String> = HashSet::new();
    let mut files_read: HashSet<String> = HashSet::new();
    let mut facts = Facts::default();
    // Where the time goes, and how many definitions were read.
    let mut timing = Timing::default();
    for chunk in source_ids.chunks(CHUNK) {
        if table.len() + facts.len() > KEPT_DEFINITIONS {
            table = SymbolTable::new();
            facts = facts.emptied();
            names_read.clear();
            files_read.clear();
        }
        let started = Instant::now();
        let refs = db.get_symbol_refs_for_sources(chunk).await?;
        timing.references += started.elapsed();
        let started = Instant::now();
        // The names of the sources whose references name their supertypes,
        // which the edges to those record, and their kinds, which decide
        // whether they extend or implement them: the definitions read for a
        // chunk hold a source only when something names it, and an interface
        // nobody named would be taken for implementing the one it extends.
        let supertyped: Vec<EntityId> = refs
            .iter()
            .filter(|stored| {
                matches!(
                    stored.reference.kind,
                    RelationshipType::Inherits | RelationshipType::Implements
                )
            })
            .map(|stored| stored.reference.source_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let names_of: HashMap<EntityId, (String, String)> = db
            .get_entity_names_by_ids(&supertyped)
            .await?
            .into_iter()
            .map(|source| (source.id, (source.name, source.entity_type)))
            .collect();
        // The types of the sources that make calls or uses, which their
        // `self` and `this` name (`self.total()`, `self.MAX`), and whose
        // members they may name without it.
        let qualifying: Vec<EntityId> = refs
            .iter()
            .filter(|stored| {
                matches!(
                    stored.reference.kind,
                    RelationshipType::Calls | RelationshipType::References
                )
            })
            .map(|stored| stored.reference.source_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let owners_of: HashMap<EntityId, String> = db
            .get_member_owners(&qualifying)
            .await?
            .into_iter()
            .collect();
        let files: Vec<String> = refs
            .iter()
            .map(|stored| stored.file_path.as_str())
            .filter(|file| !files_read.contains(*file))
            .collect::<HashSet<_>>()
            .into_iter()
            .map(str::to_string)
            .collect();
        let imports = db.get_file_imports(&files).await?;
        files_read.extend(files);

        // Every entity a reference, or an import it may resolve through,
        // could name — and the module or type a call's path names, which
        // decides what the call may be of — that no chunk before read.
        let mut names: HashSet<String> = refs
            .iter()
            .flat_map(|stored| {
                let path = CallScope::of(
                    stored.reference.qualifier.as_deref(),
                    None,
                    &stored.reference.target_name,
                    &stored.language,
                )
                .path();
                std::iter::once(stored.reference.target_name.as_str()).chain(path)
            })
            .filter(|name| !names_read.contains(*name))
            .map(str::to_string)
            .collect();
        names.extend(
            refs.iter()
                .filter_map(constructor_named)
                .filter(|name| !names_read.contains(name)),
        );
        names.extend(
            imports
                .values()
                .flatten()
                .map(|import| import.original_name.as_ref().unwrap_or(&import.local_name))
                .filter(|name| !names_read.contains(*name))
                .cloned(),
        );
        let names: Vec<String> = names.into_iter().collect();
        for entry in db.get_symbol_entries_named(&names, resolution.root).await? {
            timing.definitions_read += 1;
            table.add_entry(entry);
        }
        names_read.extend(names);
        for (file, file_imports) in imports {
            table.add_imports(Path::new(&file), file_imports);
        }
        timing.definitions += started.elapsed();

        // What each reference is made on, as far as the project's files tell.
        let started = Instant::now();
        for stored in &refs {
            facts.file(&stored.file_path, &stored.language);
        }
        facts.add_imports_of(refs.iter().map(|stored| stored.file_path.as_str()));
        let (receivers, dependents) = follow_receivers(
            db,
            &refs,
            &owners_of,
            &mut facts,
            &mut table,
            resolution.root,
        )
        .await?;
        db.add_type_dependents(dependents).await?;
        let types = Types::new(&facts, &table);
        timing.receivers += started.elapsed();

        // The chunk's sources in groups whose references stay under
        // `REFS_PER_WRITE`, each resolved and written on its own: a chunk of
        // test files can make ten times the references of another, and every
        // edge of a group is held until it is written. A group holds every
        // reference of its sources, so their edges are replaced at once.
        let mut by_source: HashMap<EntityId, Vec<&StoredRef>> = HashMap::new();
        for stored in &refs {
            by_source
                .entry(stored.reference.source_id)
                .or_default()
                .push(stored);
        }
        let mut group: Vec<EntityId> = Vec::new();
        let mut group_refs: Vec<&StoredRef> = Vec::new();
        for (index, &source) in chunk.iter().enumerate() {
            group.push(source);
            if let Some(source_refs) = by_source.get(&source) {
                group_refs.extend(source_refs);
            }
            if group_refs.len() < REFS_PER_WRITE && index + 1 < chunk.len() {
                continue;
            }
            let started = Instant::now();
            let mut edges = Vec::new();
            for stored in &group_refs {
                let header = names_of.get(&stored.reference.source_id);
                let source = RefSource {
                    id: stored.reference.source_id,
                    name: header.map(|(name, _)| name.as_str()),
                    kind: header.map(|(_, kind)| kind.as_str()),
                    file_path: Path::new(&stored.file_path),
                    language: &stored.language,
                    owner: owners_of
                        .get(&stored.reference.source_id)
                        .map(String::as_str),
                };
                let member = receiver_key(stored, source.owner)
                    .and_then(|key| receivers.get(&key))
                    .and_then(|receiver| {
                        resolve_member(
                            &table,
                            &types,
                            &source,
                            &stored.reference,
                            receiver,
                            resolution.cross_file_calls,
                            resolution.fanout,
                        )
                    });
                edges.extend(resolve_reference(
                    &table,
                    &source,
                    &stored.reference,
                    member,
                    resolution.cross_file_calls,
                    resolution.fanout,
                ));
            }
            let mut edges = merge_lines(edges);
            let reverse = generate_reverse_relationships(&edges);
            edges.extend(reverse);
            // A source's file is its references'; a target's, its definition's.
            let file_of: HashMap<EntityId, &str> = group_refs
                .iter()
                .map(|stored| (stored.reference.source_id, stored.file_path.as_str()))
                .collect();
            let file = |id: EntityId| {
                file_of
                    .get(&id)
                    .copied()
                    .or_else(|| table.get_by_id(id).and_then(|e| e.file_path.to_str()))
            };
            let crosses: Vec<bool> = edges
                .iter()
                .map(|edge| file(edge.source_id) != file(edge.target_id))
                .collect();
            timing.resolving += started.elapsed();

            let started = Instant::now();
            let written = match write {
                Write::Replace => db.replace_edges_of_sources(&group, edges).await?,
                Write::Insert => db.insert_relationships(edges).await?,
            };
            timing.writing += started.elapsed();
            for (crosses, _) in crosses.iter().zip(written).filter(|(_, written)| *written) {
                inserted += 1;
                if *crosses {
                    cross_file += 1;
                }
            }
            group.clear();
            group_refs.clear();
        }
    }
    tracing::debug!(
        "Derived the edges of {} sources: references read in {:.1}s, {} definitions in {:.1}s, \
         receivers in {:.1}s, resolved in {:.1}s, written in {:.1}s",
        source_ids.len(),
        timing.references.as_secs_f64(),
        timing.definitions_read,
        timing.definitions.as_secs_f64(),
        timing.receivers.as_secs_f64(),
        timing.resolving.as_secs_f64(),
        timing.writing.as_secs_f64(),
    );
    Ok((inserted, cross_file))
}

/// What tells one receiver from another: the steps to it, the file they were
/// recorded in, and the type of the member they were.
type ReceiverKey<'r> = (Option<&'r str>, &'r str, Option<&'r str>);

/// The receiver of `stored`, made in a member of `owner`: what it is written
/// on, or the member's own type where a name alone may be of its members.
/// `None` when it has none, or its file does not tell what that is.
fn receiver_key<'r>(stored: &'r StoredRef, owner: Option<&'r str>) -> Option<ReceiverKey<'r>> {
    let reference = &stored.reference;
    if !matches!(
        reference.kind,
        RelationshipType::Calls | RelationshipType::References
    ) {
        return None;
    }
    let own =
        reference.qualifier.is_none() && owner.is_some() && calls_own_members(&stored.language);
    (reference.receiver.is_some() || own).then_some((
        reference.receiver.as_deref(),
        stored.file_path.as_str(),
        owner,
    ))
}

/// The whole name of the Dart constructor `stored` may be a call of:
/// `Cart.empty()` is defined as `Cart.empty`.
fn constructor_named(stored: &StoredRef) -> Option<String> {
    if stored.language != "dart" {
        return None;
    }
    let of = last_segment(stored.reference.qualifier.as_deref()?);
    of.starts_with(char::is_uppercase)
        .then(|| format!("{of}.{}", stored.reference.target_name))
}

/// How often what is read is followed further: a field's type, its member's,
/// a type that extends, an alias are each in a file of their own.
const ROUNDS: usize = 16;

/// Follow the receiver of each of `refs` through what the project's files say
/// their names give, read into `facts` as it is asked for, with the imports of
/// the files that say it into `table`. Returns each receiver, and for each
/// file the names its receivers were followed by.
#[allow(clippy::type_complexity)]
async fn follow_receivers<'r>(
    db: &Database,
    refs: &'r [StoredRef],
    owners_of: &'r HashMap<EntityId, String>,
    facts: &mut Facts,
    table: &mut SymbolTable,
    root: &Path,
) -> Result<(
    HashMap<ReceiverKey<'r>, Receiver>,
    Vec<(String, Vec<String>)>,
)> {
    let mut receivers: HashMap<ReceiverKey, Receiver> = HashMap::new();
    let mut asked_by: HashMap<&str, HashSet<String>> = HashMap::new();
    let mut pending: Vec<(ReceiverKey, FileId)> = Vec::new();
    // The names each receiver starts with and steps through, read at once.
    let mut wanted: HashSet<String> = HashSet::from([ANY_TYPE.to_string()]);
    for stored in refs {
        // What a path names, and a constructor's whole name, no reference has
        // for its own.
        let path = CallScope::of(
            stored.reference.qualifier.as_deref(),
            None,
            &stored.reference.target_name,
            &stored.language,
        )
        .path()
        .map(path_key);
        let named = path.into_iter().chain(constructor_named(stored));
        asked_by
            .entry(stored.file_path.as_str())
            .or_default()
            .extend(named);
        let owner = owners_of
            .get(&stored.reference.source_id)
            .map(String::as_str);
        let Some(key) = receiver_key(stored, owner) else {
            continue;
        };
        // An extension method's, or a field's of the type around.
        let is_asked_by_name = stored.language == "c_sharp" || stored.reference.qualifier.is_none();
        if is_asked_by_name && !wanted.contains(&stored.reference.target_name) {
            wanted.insert(stored.reference.target_name.clone());
        }
        if receivers.insert(key, Receiver::Unknown).is_some() {
            continue;
        }
        pending.push((key, facts.file(&stored.file_path, &stored.language)));
        for name in key
            .0
            .unwrap_or_default()
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '@')))
            .chain(owner)
        {
            if !name.is_empty() && !wanted.contains(name) {
                wanted.insert(name.to_string());
            }
        }
    }
    for _ in 0..ROUNDS {
        let names: Vec<String> = wanted
            .drain()
            .filter(|name| !facts.has_read(name))
            .collect();
        if !names.is_empty() {
            let found = db.get_type_facts_named(&names, root).await?;
            facts.add(&names, found);
        }
        let mut imports_wanted: HashSet<FileId> = HashSet::new();
        let mut places_wanted = false;
        let mut unfinished = Vec::new();
        {
            let types = Types::new(facts, table);
            for (key, file) in pending {
                let receiver = types.receiver(key.0, file, key.2);
                let missing = types.take_wanted();
                if !missing.names.is_empty() || !missing.imports.is_empty() || missing.places {
                    unfinished.push((key, file));
                }
                wanted.extend(missing.names);
                imports_wanted.extend(missing.imports);
                places_wanted |= missing.places;
                asked_by.entry(key.1).or_default().extend(missing.asked);
                receivers.insert(key, receiver);
            }
        }
        if unfinished.is_empty() {
            break;
        }
        pending = unfinished;
        if places_wanted && !facts.has_places() {
            facts.set_places(read_places(db, root).await?);
        }
        let files: Vec<String> = imports_wanted
            .iter()
            .map(|&file| facts.path(file).to_string_lossy().into_owned())
            .collect();
        for (file, imports) in db.get_file_imports(&files).await? {
            table.add_imports(Path::new(&file), imports);
        }
        facts.add_imports_of(files.iter().map(String::as_str));
    }
    let dependents = asked_by
        .into_iter()
        .map(|(file, names)| (file.to_string(), names.into_iter().collect()))
        .collect();
    Ok((receivers, dependents))
}

/// The places of the project under `root`.
async fn read_places(db: &Database, root: &Path) -> Result<Places> {
    let paths = db.get_file_paths_under(root).await?;
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || Places::of(&root, paths.iter().map(String::as_str)))
        .await
        .map_err(|e| crate::error::Error::task_join("read the project's packages", e))
}

/// One edge for each source, target and kind among `edges`, on the lines of
/// all of them (`"lines"`, in order): the references a source makes to one
/// definition yield one edge, which the database would otherwise keep with
/// the first reference's line alone. The edge is ambiguous only when each of
/// those references left the definition one of several.
fn merge_lines(edges: Vec<Relationship>) -> Vec<Relationship> {
    let lines = |edge: &Relationship| -> Vec<u64> {
        edge.metadata
            .as_ref()
            .and_then(|metadata| metadata["lines"].as_array())
            .map(|lines| lines.iter().filter_map(serde_json::Value::as_u64).collect())
            .unwrap_or_default()
    };
    let mut merged: Vec<Relationship> = Vec::with_capacity(edges.len());
    let mut at: HashMap<(EntityId, EntityId, RelationshipType), usize> = HashMap::new();
    for edge in edges {
        let key = (edge.source_id, edge.target_id, edge.relationship_type);
        let Some(&index) = at.get(&key) else {
            at.insert(key, merged.len());
            merged.push(edge);
            continue;
        };
        let kept = &mut merged[index];
        let mut all = lines(kept);
        all.extend(lines(&edge));
        all.sort_unstable();
        all.dedup();
        let certain = !edge.is_ambiguous();
        if let Some(fields) = kept.metadata.as_mut().and_then(|m| m.as_object_mut()) {
            fields.insert("lines".to_string(), serde_json::json!(all));
            if certain {
                fields.remove("ambiguous");
                fields.remove("candidates");
            }
        }
    }
    merged
}

/// Where [`rebuild_edges_for_sources`] spent its time.
#[derive(Debug, Default)]
struct Timing {
    /// Reading the sources' references.
    references: Duration,
    /// Reading the names of supertyped sources, their files' imports and the
    /// definitions named.
    definitions: Duration,
    /// How many definitions were read.
    definitions_read: usize,
    /// Reading what the project's names give, and following the receivers of
    /// the references through it.
    receivers: Duration,
    /// Resolving the references.
    resolving: Duration,
    /// Replacing the sources' edges.
    writing: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(source: EntityId, target: EntityId, line: u32, candidates: usize) -> Relationship {
        let mut edge = Relationship {
            id: Uuid::new_v4(),
            source_id: source,
            target_id: target,
            relationship_type: RelationshipType::Calls,
            metadata: Some(serde_json::json!({"called_name": "add", "lines": [line]})),
            created_at: OffsetDateTime::now_utc(),
        };
        edge.mark_ambiguous(candidates);
        edge
    }

    /// The calls a source makes to one definition make one edge, on all their
    /// lines; it is ambiguous only when each call left the definition one of
    /// several. Calls to another definition make an edge of their own.
    #[test]
    fn the_references_to_one_definition_make_one_edge_on_all_their_lines() {
        let (caller, add, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let merged = merge_lines(vec![
            call(caller, add, 9, 2),
            call(caller, other, 9, 2),
            call(caller, add, 4, 2),
        ]);
        assert_eq!(merged.len(), 2);
        let lines = |edge: &Relationship| edge.metadata.as_ref().unwrap()["lines"].clone();
        assert_eq!(lines(&merged[0]), serde_json::json!([4, 9]));
        assert!(merged[0].is_ambiguous(), "every call was ambiguous");
        assert_eq!(lines(&merged[1]), serde_json::json!([9]));

        let merged = merge_lines(vec![call(caller, add, 9, 2), call(caller, add, 4, 1)]);
        assert_eq!(merged.len(), 1);
        assert!(!merged[0].is_ambiguous(), "one call was certain");
        assert!(
            merged[0]
                .metadata
                .as_ref()
                .unwrap()
                .get("candidates")
                .is_none()
        );
    }
}
