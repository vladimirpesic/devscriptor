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

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::database::connection::ConnectionPool;
use crate::database::load::NewEdges;
use crate::database::{Database, StoredRef, operations, type_facts};
use crate::entities::{EntityId, Relationship, RelationshipType, SymbolRef, is_type_definition};
use crate::error::{Error, Result};
use crate::graph::overloads::{self, Asked};
use crate::graph::places::Places;
use crate::graph::typing::{
    Facts, FileId, PASSED_ON, Receiver, Types, Wanted, is_parameter, path_key, submodule, universal,
};
use crate::parser::SymbolEntry;
use crate::parser::cross_file::{
    SymbolResolution, is_common_builtin, is_global, is_standard_macro,
};
use crate::parser::overloads::Argument;
use crate::parser::relationship_extraction::generate_reverse_relationships;
use crate::parser::standard_methods::is_standard_method;
use crate::parser::symbol_table::{
    self, CallScope, MACRO, SymbolTable, Taken, calls_own_members, is_value_definition,
    last_segment, same_type_name,
};
use crate::parser::typing::{ANY_TYPE, Chain};
use crate::utils::release_freed_memory;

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
    given: symbol_table::Given<'_>,
    member: Option<SymbolResolution>,
    cross_file_calls: bool,
    fanout: usize,
) -> Vec<Relationship> {
    let name = reference.target_name.as_str();
    let resolution = member.unwrap_or_else(|| {
        resolve_named(table, source, reference, given, cross_file_calls, fanout)
    });
    let metadata = |kind| match kind {
        RelationshipType::Calls => {
            serde_json::json!({ "called_name": name, "lines": [reference.line] })
        }
        RelationshipType::References => {
            serde_json::json!({ "used_name": name, "lines": [reference.line] })
        }
        RelationshipType::Inherits | RelationshipType::Implements => {
            serde_json::json!({ "child": source.name, "parent": name, "lines": [reference.line] })
        }
        _ => serde_json::json!({ "type_reference": name, "lines": [reference.line] }),
    };
    resolution
        .entity_ids()
        .iter()
        .filter(|&&target_id| target_id != source.id)
        .map(|&target_id| {
            let kind = |id| table.get_by_id(id).map_or("", |e| e.entity_type.as_str());
            let relationship_type = match reference.kind {
                RelationshipType::Inherits => {
                    crate::parser::relationship_extraction::extended_kind(
                        source.kind.unwrap_or_else(|| kind(source.id)),
                        kind(target_id),
                    )
                }
                // A type passed on, caught or compared with is one used.
                RelationshipType::References if is_type_definition(kind(target_id)) => {
                    RelationshipType::Uses
                }
                kind => kind,
            };
            let mut relationship = Relationship {
                source_id: source.id,
                target_id,
                relationship_type,
                metadata: Some(metadata(relationship_type)),
            };
            relationship.mark_ambiguous(resolution.candidates());
            relationship
        })
        .collect()
}

/// The definitions `reference` may be of by its name, what it is written on
/// and what its file imports.
fn resolve_named(
    table: &SymbolTable,
    source: &RefSource<'_>,
    reference: &SymbolRef,
    given: symbol_table::Given<'_>,
    cross_file_calls: bool,
    fanout: usize,
) -> SymbolResolution {
    let name = reference.target_name.as_str();
    let file = source.file_path;
    if let Some(Taken::At(lines)) = reference.qualifier.as_deref().and_then(Taken::read) {
        let given = matches!(
            reference.kind,
            RelationshipType::Calls | RelationshipType::References
        )
        .then_some(given);
        return table.resolve_at(name, lines, file, given, fanout);
    }
    match reference.kind {
        RelationshipType::Calls => {
            // A name a built-in of the caller's language has (`print`, `fmt`) is
            // the built-in, unless the file imports a definition of it. Go's
            // `new` is no Rust built-in: read for every language, it made a
            // Rust `Order::new()` a call no other file could answer.
            let is_macro = reference.qualifier.as_deref() == Some(MACRO);
            // In C, whose library's functions a project may write itself, it is
            // the project's where its header is included.
            let is_c = matches!(source.language, "c" | "cpp" | "cuda" | "objective_c");
            let builtin = ((is_macro && is_standard_macro(name))
                || is_common_builtin(name, source.language)
                || (reference.qualifier.is_none() && is_global(name, source.language)))
                && !table.imports_name(file, name)
                && !(is_c && table.includes_header_of(file, name));
            // A qualified call is of a member of the type its qualifier names,
            // and one through a path of nothing else.
            let scope = scope_of(source, reference);
            // What every type has is another's when the value is but named
            // alike: `reader.Value.ToString()` is not `JValue`'s.
            let is_of_any = universal(name, source.language).is_some()
                && scope.named().is_some_and(|value| {
                    !table.owners_of(name).any(|ty| same_type_name(ty, value))
                });
            if is_of_any {
                SymbolResolution::Unresolved
            } else if !cross_file_calls || builtin {
                table.resolve_local(name, scope, file, source.language, given, fanout)
            } else {
                table.resolve_call_in(name, scope, file, source.language, given, fanout)
            }
        }
        RelationshipType::Uses | RelationshipType::Inherits | RelationshipType::Implements => {
            table.resolve_type_in(name, file, source.language, fanout)
        }
        // A name used as a value — a constant or property read
        // (`ReeferLimits.MAX_CELSIUS`), a function passed
        // (`HandleFunc("/x", handleCheckout)`): only a constant or a function
        // is one, a member of the type its qualifier names first.
        RelationshipType::References => {
            let scope = scope_of(source, reference);
            table.resolve_value_in(name, scope, file, source.language, fanout)
        }
        _ => SymbolResolution::Unresolved,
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
#[allow(clippy::too_many_arguments)]
fn resolve_member(
    table: &SymbolTable,
    types: &Types<'_>,
    source: &RefSource<'_>,
    reference: &SymbolRef,
    given: symbol_table::Given<'_>,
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
            && (!is_value || is_value_definition(&entry.entity_type, &entry.language))
    };
    let of = match receiver {
        Receiver::Unknown | Receiver::Itself(..) => return None,
        Receiver::Module(module, file) => {
            let holding = types.holding(module, *file);
            if let Some((real, there)) = types.given_out_by(module, Some(name), *file) {
                return Some(table.resolve_free(real, there, is_value, fanout));
            }
            return table.resolve_in_module(
                name,
                source.file_path,
                source.language,
                |entry| fits(entry).then(|| holding.of(&entry.file_path)).flatten(),
                given,
                fanout,
            );
        }
        Receiver::Outside => &[][..],
        Receiver::Of(of) => of.as_slice(),
    };
    let member_of = |owner: &str, near: &Path, given, fits: &dyn Fn(&SymbolEntry) -> bool| {
        table.resolve_member(name, owner, near, source.language, fits, given, fanout)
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
        // Of a project's own types, one whose member takes none of what is
        // given is passed over for one it extends.
        let given = symbol_table::Given {
            strictly: strictly && passes.len() > 1 && of.len() > 1,
            ..given
        };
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
                given,
                fanout,
            )
        {
            return Some(constructor);
        }
        for ty in of {
            let near = ty.home.map_or(source.file_path, |home| types.path(home));
            let found = member_of(&ty.name, near, given, &|entry| {
                fits(entry) && types.may_extend(ty, &entry.file_path, &entry.language)
            });
            if found.is_some() {
                return found;
            }
        }
        // Python's `Cart.Item()`, a type in a type.
        if !is_own && let Some((fact, holder)) = types.type_in(of, name) {
            let there = types.path(fact);
            return table.resolve_type_of(name, there, Some(holder), fanout);
        }
        // A name of its own type's or of anything else.
        if is_own {
            continue;
        }
        // One is given what it is called on besides the arguments.
        let takes_on = |entry: &SymbolEntry| match (entry.arity, reference.arguments) {
            (Some(arity), Some(arguments)) => arity.takes(arguments.saturating_add(1)),
            _ => true,
        };
        for (owner, file) in types.extensions(name, of) {
            let file = types.path(file);
            let found = member_of(&owner, file, given, &|entry| {
                fits(entry) && takes_on(entry) && entry.file_path == file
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
            return member_of(owner, source.file_path, given, &fits);
        }
    }
    // A field, which no definition is recorded for: the name is its own type's
    // whatever else has it. Java calls no field.
    if is_own && (is_value || source.language != "java") && types.is_field(name, of) {
        return Some(SymbolResolution::Unresolved);
    }
    // Every type's own, though none of the project's writes it: `getClass()`.
    if is_own && !is_value && universal(name, source.language).is_some() {
        return Some(SymbolResolution::Unresolved);
    }
    // `get(key)` in a type that extends a library's map is that one's.
    if is_own && of.iter().any(|ty| ty.home.is_none()) && is_standard_method(name, source.language)
    {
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

/// What [`derive_edges`] has written.
enum Job {
    /// The edges derived from `sources`, each with whether it joins entities
    /// of different files.
    Edges {
        sources: Vec<EntityId>,
        edges: Vec<Relationship>,
        crosses: Vec<bool>,
    },
    /// The names each file's references were followed by.
    Dependents(Vec<(String, Vec<String>)>),
    /// There is no more to come.
    End,
}

/// The thread that writes what [`derive_edges`] derives, while it derives more:
/// either takes about as long as the other. At most one job waits for the one
/// being written, so three groups of edges are held at once.
struct Writer {
    jobs: mpsc::Sender<Job>,
    thread: JoinHandle<Result<Stored>>,
}

/// What a [`Writer`] stored: how many edges, how many of those join entities
/// of different files, and how long it took.
#[derive(Debug, Default)]
struct Stored {
    inserted: usize,
    cross_file: usize,
    writing: Duration,
}

impl Writer {
    fn start(pool: ConnectionPool, write: Write) -> Self {
        let (jobs, waiting) = mpsc::channel(1);
        let thread = tokio::task::spawn_blocking(move || match write {
            Write::Replace => Self::replace(&pool, waiting),
            Write::Insert => Self::insert(&pool, waiting),
        });
        Self { jobs, thread }
    }

    /// Store each job as it comes, in place of the edges its sources had.
    fn replace(pool: &ConnectionPool, mut jobs: mpsc::Receiver<Job>) -> Result<Stored> {
        let conn = pool.get()?;
        let mut stored = Stored::default();
        while let Some(job) = jobs.blocking_recv() {
            let started = Instant::now();
            match job {
                Job::Dependents(dependents) => type_facts::add_dependents(&conn, &dependents)?,
                Job::Edges {
                    sources,
                    edges,
                    crosses,
                } => {
                    let written = operations::replace_edges_of_sources(&conn, &sources, &edges)?;
                    for (crosses, _) in crosses.iter().zip(written).filter(|(_, written)| *written)
                    {
                        stored.inserted += 1;
                        stored.cross_file += usize::from(*crosses);
                    }
                }
                Job::End => break,
            }
            stored.writing += started.elapsed();
        }
        Ok(stored)
    }

    /// Store the jobs of new sources, once all have come.
    fn insert(pool: &ConnectionPool, mut jobs: mpsc::Receiver<Job>) -> Result<Stored> {
        let new = NewEdges::new(pool)?;
        let mut writing = Duration::ZERO;
        loop {
            let job = jobs.blocking_recv();
            let started = Instant::now();
            match job {
                Some(Job::Dependents(dependents)) => new.add_dependents(&dependents)?,
                Some(Job::Edges { edges, crosses, .. }) => new.add(&edges, &crosses)?,
                Some(Job::End) => {
                    let (inserted, cross_file) = new.store()?;
                    return Ok(Stored {
                        inserted,
                        cross_file,
                        writing: writing + started.elapsed(),
                    });
                }
                // The derivation failed or was cancelled.
                None => return Ok(Stored::default()),
            }
            writing += started.elapsed();
        }
    }

    /// Have `job` written, after those before it.
    async fn write(&mut self, job: Job) -> Result<()> {
        if self.jobs.send(job).await.is_ok() {
            return Ok(());
        }
        // The thread ends before its jobs do only at an error.
        self.ended().await.and(Err(Error::Generic(
            "the thread that writes edges ended early".to_string(),
        )))
    }

    /// What was stored, once every job is written.
    async fn finish(mut self) -> Result<Stored> {
        self.write(Job::End).await?;
        self.ended().await
    }

    async fn ended(&mut self) -> Result<Stored> {
        (&mut self.thread)
            .await
            .map_err(|error| Error::task_join("write edges", error))?
    }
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
    let mut writer = Writer::start(db.conn_pool().clone(), write);
    // The definitions of every name read so far, and the imports of every
    // file: all a name has under the root, or all a file has.
    let mut table = SymbolTable::new();
    let mut files_read: HashSet<String> = HashSet::new();
    let mut facts = Facts::default();
    // Where the time goes, and how many definitions were read.
    let mut timing = Timing::default();
    for chunk in source_ids.chunks(CHUNK) {
        if table.len() + facts.len() > KEPT_DEFINITIONS {
            table = SymbolTable::new();
            facts = facts.emptied();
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
        // The types the sources are members of, or are, which their `self`
        // and `this` name (`self.total()`, `self.MAX`), and whose members and
        // types they may name without it.
        let qualifying: Vec<EntityId> = refs
            .iter()
            .filter(|stored| {
                matches!(
                    stored.reference.kind,
                    RelationshipType::Calls
                        | RelationshipType::References
                        | RelationshipType::Uses
                        | RelationshipType::Inherits
                        | RelationshipType::Implements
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
            .filter(|name| !table.has_whole(name))
            .map(str::to_string)
            .collect();
        names.extend(
            refs.iter()
                .filter_map(constructor_named)
                .filter(|name| !table.has_whole(name)),
        );
        names.extend(
            imports
                .values()
                .flatten()
                .map(|import| import.original_name.as_ref().unwrap_or(&import.local_name))
                .filter(|name| !table.has_whole(name))
                .cloned(),
        );
        let names: Vec<String> = names.into_iter().collect();
        let entries = db.get_symbol_entries_named(&names, resolution.root).await?;
        timing.definitions_read += entries.len();
        table.add_whole(names, entries);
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
        writer.write(Job::Dependents(dependents)).await?;
        // The types that what the references name stands for: `Hono` of an
        // `export { Hono as HonoBase }`.
        let names: Vec<String> = receivers
            .values()
            .filter_map(|receiver| match receiver {
                Receiver::Itself(name, ..) if !table.has_whole(name) => Some(name.to_string()),
                _ => None,
            })
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let entries = db.get_symbol_entries_named(&names, resolution.root).await?;
        timing.definitions_read += entries.len();
        table.add_whole(names, entries);
        let sources = Sources {
            names: &names_of,
            owners: &owners_of,
            receivers: &receivers,
            resolution,
        };
        // Of the calls that several definitions are equally good for, what
        // each gives and those take. What finding them asks for is read, and
        // those that asked are gone over again: what one is of does not depend
        // on what another had read.
        let mut asked_by = AskedBy::default();
        let mut tied = Vec::new();
        let mut pending: Vec<&StoredRef> = refs.iter().collect();
        while !pending.is_empty() {
            let mut missing = Wanted::default();
            let types = Types::new(&facts, &table);
            pending.retain(|&stored| {
                let found = sources.tied(&table, &types, stored);
                let is_unfinished = asked_by.settle(stored, &types, &mut missing);
                if !is_unfinished {
                    tied.extend(found.map(|asks| (stored, asks)));
                }
                is_unfinished
            });
            drop(types);
            read_wanted(db, missing, &mut facts, &mut table, resolution.root).await?;
        }
        let (given, dependents) =
            follow_given(db, &tied, &mut facts, &mut table, resolution.root).await?;
        writer.write(Job::Dependents(dependents)).await?;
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
            let mut pending = group_refs.clone();
            while !pending.is_empty() {
                let mut missing = Wanted::default();
                let types = Types::new(&facts, &table);
                pending.retain(|&stored| {
                    let source = sources.source_of(stored);
                    let narrow = |candidates: &mut Vec<&SymbolEntry>, strictly: bool| {
                        if let Some(list) = stored.reference.given.as_deref() {
                            overloads::narrow(
                                candidates,
                                list,
                                &stored.language,
                                strictly,
                                |at| given.argument(stored, source.owner, at),
                                |asked| given.known.get(asked).cloned(),
                            );
                        }
                    };
                    let found = sources.edges_of(&table, &types, stored, &source, &narrow);
                    let is_unfinished = asked_by.settle(stored, &types, &mut missing);
                    if !is_unfinished {
                        edges.extend(found);
                    }
                    is_unfinished
                });
                drop(types);
                read_wanted(db, missing, &mut facts, &mut table, resolution.root).await?;
            }
            let mut edges = merge_lines(edges);
            let reverse = generate_reverse_relationships(&edges);
            edges.extend(reverse);
            // In the order of their key, which keeps the pages they go to at hand.
            edges.sort_unstable_by_key(|edge| {
                (
                    edge.source_id,
                    edge.relationship_type.as_str(),
                    edge.target_id,
                )
            });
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

            let sources = std::mem::take(&mut group);
            writer
                .write(Job::Edges {
                    sources,
                    edges,
                    crosses,
                })
                .await?;
            group_refs.clear();
        }
        writer.write(Job::Dependents(asked_by.dependents())).await?;
        let started = Instant::now();
        release_freed_memory();
        timing.releasing += started.elapsed();
    }
    let stored = writer.finish().await?;
    tracing::debug!(
        "Derived the edges of {} sources: references read in {:.1}s, {} definitions in {:.1}s, \
         receivers in {:.1}s, resolved in {:.1}s; written meanwhile in {:.1}s; releasing {:.2}s",
        source_ids.len(),
        timing.references.as_secs_f64(),
        timing.definitions_read,
        timing.definitions.as_secs_f64(),
        timing.receivers.as_secs_f64(),
        timing.resolving.as_secs_f64(),
        stored.writing.as_secs_f64(),
        timing.releasing.as_secs_f64(),
    );
    Ok((stored.inserted, stored.cross_file))
}

/// What is known of the sources of a chunk's references.
struct Sources<'a> {
    /// The names and kinds of those that name their supertypes.
    names: &'a HashMap<EntityId, (String, String)>,
    /// The types those that make calls or uses are members of.
    owners: &'a HashMap<EntityId, String>,
    /// What the calls and uses are made on.
    receivers: &'a HashMap<Key<'a>, Receiver>,
    resolution: Resolution<'a>,
}

impl<'a> Sources<'a> {
    /// The entity `stored` is made in.
    fn source_of(&self, stored: &'a StoredRef) -> RefSource<'a> {
        let header = self.names.get(&stored.reference.source_id);
        RefSource {
            id: stored.reference.source_id,
            name: header.map(|(name, _)| name.as_str()),
            kind: header.map(|(_, kind)| kind.as_str()),
            file_path: Path::new(&stored.file_path),
            language: &stored.language,
            owner: self
                .owners
                .get(&stored.reference.source_id)
                .map(String::as_str),
        }
    }

    /// The edges of `stored`, made in `source`, of whose equally good
    /// definitions `narrow` leaves those that take what a call gives.
    fn edges_of(
        &self,
        table: &SymbolTable,
        types: &Types<'_>,
        stored: &'a StoredRef,
        source: &RefSource<'a>,
        narrow: symbol_table::Narrow<'_>,
    ) -> Vec<Relationship> {
        let given = symbol_table::Given {
            count: stored.reference.arguments,
            narrow: stored.reference.given.is_some().then_some(narrow),
            strictly: false,
        };
        let member = key_of(stored, source.owner)
            .and_then(|key| Some((key, self.receivers.get(&key)?)))
            .and_then(|(key, receiver)| match key {
                Key::Value { .. } => resolve_member(
                    table,
                    types,
                    source,
                    &stored.reference,
                    given,
                    receiver,
                    self.resolution.cross_file_calls,
                    self.resolution.fanout,
                ),
                Key::Type { .. } if stored.reference.kind == RelationshipType::Calls => {
                    resolve_made(table, types, source, receiver, given, self.resolution)
                }
                Key::Type { .. } => {
                    resolve_definition(table, types, receiver, self.resolution.fanout)
                }
                Key::Placed { .. } => Some(resolve_placed(
                    table,
                    types,
                    source,
                    receiver,
                    self.resolution,
                )),
                Key::Taken { name, .. } => Some(resolve_taken(
                    table,
                    types,
                    source,
                    &stored.reference,
                    name,
                    receiver,
                    self.resolution.fanout,
                )),
            });
        // A name that an import binds: to what its module calls otherwise, or to
        // what is none of the project's, though one of its definitions is called
        // alike.
        let member = member.or_else(|| {
            let name = stored.reference.target_name.as_str();
            let is_bare = matches!(
                stored.reference.kind,
                RelationshipType::Calls | RelationshipType::References
            ) && stored.reference.qualifier.is_none()
                && !table.sees(name, source.file_path, source.language);
            if !is_bare {
                return None;
            }
            if let Some((real, there)) = types.given_out(name, source.file_path) {
                let is_value = stored.reference.kind == RelationshipType::References;
                let fanout = self.resolution.fanout;
                return Some(if self.resolution.cross_file_calls {
                    table.resolve_free(real, there, is_value, fanout)
                } else {
                    SymbolResolution::Unresolved
                });
            }
            types
                .is_from_outside(name, source.file_path)
                .then_some(SymbolResolution::Unresolved)
        });
        resolve_reference(
            table,
            source,
            &stored.reference,
            given,
            member,
            self.resolution.cross_file_calls,
            self.resolution.fanout,
        )
    }

    /// What is to be known of what `stored` gives and of what the definitions
    /// it may be of take, when several are equally good for it, though the
    /// file tells what it gives.
    fn tied(
        &self,
        table: &SymbolTable,
        types: &Types<'_>,
        stored: &'a StoredRef,
    ) -> Option<HashSet<Asked>> {
        let given = stored.reference.given.as_deref()?;
        if !table.has_several(&stored.reference.target_name) {
            return None;
        }
        let source = self.source_of(stored);
        let asked: RefCell<HashSet<Asked>> = RefCell::default();
        self.edges_of(table, types, stored, &source, &|candidates, strictly| {
            let parameters = candidates
                .iter()
                .flat_map(|entry| overloads::asked_of(entry));
            asked.borrow_mut().extend(parameters);
            // It may be of none of these, and then of a supertype's.
            if strictly {
                candidates.clear();
            }
        });
        let mut asked = asked.into_inner();
        if asked.is_empty() {
            return None;
        }
        let count = Argument::decode(given).len();
        asked.extend((0..count).filter_map(|at| argument_asked(stored, source.owner, at)));
        Some(asked)
    }
}

/// The names that the references of each file were resolved by, other than
/// their own.
#[derive(Default)]
struct AskedBy<'r>(HashMap<&'r str, HashSet<String>>);

impl<'r> AskedBy<'r> {
    /// Note what resolving `stored` asked `types` for, and add to `missing`
    /// what of it is still to be read. Returns whether there is any: `stored`
    /// is then to be resolved again.
    fn settle(&mut self, stored: &'r StoredRef, types: &Types<'_>, missing: &mut Wanted) -> bool {
        let mut wanted = types.take_wanted();
        wanted.asked.remove(&stored.reference.target_name);
        if !wanted.asked.is_empty() {
            self.0
                .entry(&stored.file_path)
                .or_default()
                .extend(wanted.asked.drain());
        }
        let is_missing = wanted.is_missing();
        missing.add_missing(&mut wanted);
        is_missing
    }

    fn dependents(self) -> Vec<(String, Vec<String>)> {
        self.0
            .into_iter()
            .map(|(file, names)| (file.to_string(), names.into_iter().collect()))
            .collect()
    }
}

/// What is followed through the project's files, by the `file` it is written
/// in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key<'r> {
    /// The value that `steps` lead to in a member of the type `owner`; without
    /// steps, one of that type.
    Value {
        steps: Option<&'r str>,
        file: &'r str,
        owner: Option<&'r str>,
    },
    /// The type `name`, as `path` qualifies it, in the code of the type
    /// `owner`.
    Type {
        name: &'r str,
        path: Option<&'r str>,
        file: &'r str,
        owner: Option<&'r str>,
    },
    /// The `name` an import takes from `module`.
    Taken {
        name: &'r str,
        module: &'r str,
        file: &'r str,
    },
    /// The `name` that PHP finds in `namespace`.
    Placed {
        name: &'r str,
        namespace: &'r str,
        file: &'r str,
    },
}

impl<'r> Key<'r> {
    const fn file(self) -> &'r str {
        match self {
            Self::Value { file, .. }
            | Self::Type { file, .. }
            | Self::Taken { file, .. }
            | Self::Placed { file, .. } => file,
        }
    }

    /// The value that was `asked`.
    fn asked((steps, file, owner): &'r Asked) -> Self {
        Self::Value {
            steps: Some(steps),
            file,
            owner: owner.as_deref(),
        }
    }

    /// Ask for the names it starts with and goes through.
    fn want_names(self, wanted: &mut HashSet<String>) {
        let mut want = |text: &str| {
            for name in text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '@')))
            {
                if !name.is_empty() && !wanted.contains(name) {
                    wanted.insert(name.to_string());
                }
            }
        };
        match self {
            Self::Value { steps, owner, .. } => {
                want(steps.unwrap_or_default());
                want(owner.unwrap_or_default());
            }
            Self::Type { name, path, .. } => {
                want(name);
                want(path.unwrap_or_default());
            }
            Self::Placed { name, .. } => want(name),
            Self::Taken { .. } => {}
        }
    }

    /// What it comes to, `file` being the place of its file.
    fn follow(self, types: &Types<'_>, file: FileId) -> Receiver {
        match self {
            Self::Value { steps, owner, .. } => types.receiver(steps, file, owner),
            Self::Type {
                name, path, owner, ..
            } => types.definition(name, path, file, owner),
            Self::Taken { name, module, .. } => types.module(module, name, file),
            Self::Placed {
                name, namespace, ..
            } => types.placed(name, namespace, file),
        }
    }
}

/// What decides which definitions `stored`, made in a member of `owner`, is
/// of: of a call or a use, what it is written on, or the member's own type
/// where a name alone may be of its members; of a type's name, the type.
/// `None` when it is of nothing the file tells.
fn key_of<'r>(stored: &'r StoredRef, owner: Option<&'r str>) -> Option<Key<'r>> {
    let reference = &stored.reference;
    let file = stored.file_path.as_str();
    let name = reference.target_name.as_str();
    if let Some(Taken::Under(namespace)) = reference.qualifier.as_deref().and_then(Taken::read) {
        return Some(Key::Placed {
            name,
            namespace,
            file,
        });
    }
    match reference.kind {
        RelationshipType::Calls
            if let Some(Taken::Made(path)) =
                reference.qualifier.as_deref().and_then(Taken::read) =>
        {
            Some(Key::Type {
                name,
                path: Some(path).filter(|path| !path.is_empty()),
                file,
                owner,
            })
        }
        RelationshipType::Calls | RelationshipType::References => {
            let own = reference.qualifier.is_none()
                && owner.is_some()
                && calls_own_members(&stored.language);
            (reference.receiver.is_some() || own).then_some(Key::Value {
                steps: reference.receiver.as_deref(),
                file,
                owner,
            })
        }
        // SQL's tables are known by their names alone.
        RelationshipType::Uses | RelationshipType::Inherits | RelationshipType::Implements
            if stored.language != "sql" =>
        {
            let qualifier = reference.qualifier.as_deref();
            match qualifier.and_then(Taken::read) {
                Some(Taken::At(_) | Taken::Under(_) | Taken::Made(_)) => None,
                Some(Taken::From(module) | Taken::Module(module)) => {
                    Some(Key::Taken { name, module, file })
                }
                None => Some(Key::Type {
                    name,
                    path: qualifier,
                    file,
                    owner,
                }),
            }
        }
        _ => None,
    }
}

/// The definition of the type that `receiver` says a name is of; `None` when
/// nothing tells which that is, and only the name can.
fn resolve_definition(
    table: &SymbolTable,
    types: &Types<'_>,
    receiver: &Receiver,
    fanout: usize,
) -> Option<SymbolResolution> {
    match receiver {
        Receiver::Itself(name, file, within) => {
            table.resolve_type_of(name, types.path(*file), within.as_deref(), fanout)
        }
        Receiver::Outside => Some(SymbolResolution::Unresolved),
        Receiver::Unknown | Receiver::Module(..) | Receiver::Of(_) => None,
    }
}

/// What a call in `source` makes one of the type `receiver` with: a constructor
/// that takes what is `given`, or the type; `None` when nothing tells which
/// type that is.
fn resolve_made(
    table: &SymbolTable,
    types: &Types<'_>,
    source: &RefSource<'_>,
    receiver: &Receiver,
    given: symbol_table::Given<'_>,
    resolution: Resolution<'_>,
) -> Option<SymbolResolution> {
    match receiver {
        Receiver::Itself(name, file, within) => {
            let file = types.path(*file);
            if !resolution.cross_file_calls && file != source.file_path {
                return Some(SymbolResolution::Unresolved);
            }
            table.resolve_made(name, file, within.as_deref(), given, resolution.fanout)
        }
        Receiver::Outside => Some(SymbolResolution::Unresolved),
        Receiver::Unknown | Receiver::Module(..) | Receiver::Of(_) => None,
    }
}

/// The definition in a namespace that `receiver` says a name is of, for a
/// reference in `source`.
fn resolve_placed(
    table: &SymbolTable,
    types: &Types<'_>,
    source: &RefSource<'_>,
    receiver: &Receiver,
    resolution: Resolution<'_>,
) -> SymbolResolution {
    let Receiver::Itself(name, file, _) = receiver else {
        return SymbolResolution::Unresolved;
    };
    let file = types.path(*file);
    if !resolution.cross_file_calls && file != source.file_path {
        return SymbolResolution::Unresolved;
    }
    table.resolve_free(name, file, false, resolution.fanout)
}

/// What `reference`, of an import in `source`, takes: the definitions of
/// `name` in the module that `receiver` is, or a module itself.
fn resolve_taken(
    table: &SymbolTable,
    types: &Types<'_>,
    source: &RefSource<'_>,
    reference: &SymbolRef,
    name: &str,
    receiver: &Receiver,
    fanout: usize,
) -> SymbolResolution {
    let Receiver::Module(module, file) = receiver else {
        return SymbolResolution::Unresolved;
    };
    let whole = reference
        .qualifier
        .as_deref()
        .and_then(Taken::read)
        .is_some_and(|taken| matches!(taken, Taken::Module(_)));
    let holding = types.holding(module, *file);
    // What the module's own files define, or any it may pass on.
    let found = |own: bool| {
        let holds = |entry: &SymbolEntry| {
            holding
                .of(&entry.file_path)
                .filter(|&rank| !own || rank < PASSED_ON)
        };
        table.resolve_in_module(
            name,
            source.file_path,
            source.language,
            holds,
            symbol_table::Given::default(),
            fanout,
        )
    };
    // Python's `from shop import cart` takes the module `shop.cart`.
    let of_module = || {
        let module = if whole {
            module.to_string()
        } else {
            submodule(module, name, source.language)?
        };
        table.resolve_module(name, &module, source.file_path)
    };
    let resolution = if whole {
        of_module()
    } else {
        let otherwise = || {
            let (real, there) = types.given_out_by(module, Some(name), *file)?;
            Some(table.resolve_free(real, there, false, fanout))
        };
        found(true)
            .or_else(of_module)
            .or_else(otherwise)
            .or_else(|| found(false))
    };
    resolution.unwrap_or(SymbolResolution::Unresolved)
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
) -> Result<(HashMap<Key<'r>, Receiver>, Vec<(String, Vec<String>)>)> {
    let mut seen: HashSet<Key> = HashSet::new();
    let mut asked_by: HashMap<&str, HashSet<String>> = HashMap::new();
    let mut pending: Vec<(Key, FileId)> = Vec::new();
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
        let Some(key) = key_of(stored, owner) else {
            continue;
        };
        // An extension method's, a field's of the type around, or a type's in
        // another.
        let name = stored.reference.target_name.as_str();
        let is_asked_by_name = matches!(key, Key::Value { .. })
            && (stored.language == "c_sharp"
                || stored.reference.qualifier.is_none()
                || (stored.language != "go" && name.starts_with(char::is_uppercase)));
        if is_asked_by_name && !wanted.contains(&stored.reference.target_name) {
            wanted.insert(stored.reference.target_name.clone());
        }
        if !seen.insert(key) {
            continue;
        }
        pending.push((key, facts.file(&stored.file_path, &stored.language)));
        key.want_names(&mut wanted);
    }
    let receivers = follow_keys(db, pending, wanted, facts, table, root, |key, asked| {
        asked_by.entry(key.file()).or_default().extend(asked);
    })
    .await?;
    let dependents = asked_by
        .into_iter()
        .map(|(file, names)| (file.to_string(), names.into_iter().collect()))
        .collect();
    Ok((receivers, dependents))
}

/// Follow each of `pending`, with what is said of `wanted` read first, and
/// `note` the names each was followed by.
async fn follow_keys<'k>(
    db: &Database,
    mut pending: Vec<(Key<'k>, FileId)>,
    wanted: HashSet<String>,
    facts: &mut Facts,
    table: &mut SymbolTable,
    root: &Path,
    mut note: impl FnMut(Key<'k>, HashSet<String>),
) -> Result<HashMap<Key<'k>, Receiver>> {
    let mut receivers: HashMap<Key, Receiver> = HashMap::with_capacity(pending.len());
    let mut missing = Wanted {
        names: wanted,
        ..Wanted::default()
    };
    // A field's type, its member's, a type that extends and an alias are each
    // in a file of their own, so what is read is followed further.
    while !pending.is_empty() {
        read_wanted(db, std::mem::take(&mut missing), facts, table, root).await?;
        let types = Types::new(facts, table);
        pending.retain(|&(key, file)| {
            let receiver = key.follow(&types, file);
            let mut wanted = types.take_wanted();
            note(key, std::mem::take(&mut wanted.asked));
            let is_unfinished = wanted.is_missing();
            if !is_unfinished {
                receivers.insert(key, receiver);
            }
            missing.add_missing(&mut wanted);
            is_unfinished
        });
    }
    Ok(receivers)
}

/// Read what is `missing`: what is said of its names into `facts`, the imports
/// of its files and the definitions it asks for into `table`, and the project's
/// places.
async fn read_wanted(
    db: &Database,
    missing: Wanted,
    facts: &mut Facts,
    table: &mut SymbolTable,
    root: &Path,
) -> Result<()> {
    let names: Vec<String> = missing
        .names
        .into_iter()
        .filter(|name| !facts.has_read(name))
        .collect();
    if !names.is_empty() {
        let found = db.get_type_facts_named(&names, root).await?;
        facts.add(&names, found);
    }
    let names: Vec<String> = missing
        .definitions
        .into_iter()
        .filter(|name| !table.has_whole(name))
        .collect();
    if !names.is_empty() {
        let entries = db.get_symbol_entries_named(&names, root).await?;
        table.add_whole(names, entries);
    }
    if missing.places && !facts.has_places() {
        facts.set_places(read_places(db, root).await?);
    }
    let files: Vec<String> = missing
        .imports
        .iter()
        .map(|&file| facts.path(file).to_string_lossy().into_owned())
        .collect();
    if !files.is_empty() {
        for (file, imports) in db.get_file_imports(&files).await? {
            table.add_imports(Path::new(&file), imports);
        }
        facts.add_imports_of(files.iter().map(String::as_str));
    }
    Ok(())
}

/// What the arguments of calls that several definitions are equally good for
/// are, and what the parameters of those take.
#[derive(Default)]
struct Followed {
    /// Each followed, by what was asked.
    known: HashMap<Asked, Receiver>,
}

impl Followed {
    /// What the argument at `at` of `stored`, made in a member of `owner`, is.
    fn argument(&self, stored: &StoredRef, owner: Option<&str>, at: usize) -> Option<Receiver> {
        let asked = argument_asked(stored, owner, at)?;
        self.known.get(&asked).cloned()
    }
}

/// What is asked of the argument at `at` that `stored` gives.
fn argument_asked(stored: &StoredRef, owner: Option<&str>, at: usize) -> Option<Asked> {
    let given = stored.reference.given.as_deref()?;
    let (_, value) = *Argument::decode(given).get(at)?;
    Some((
        value?.to_string(),
        stored.file_path.clone(),
        owner.map(str::to_string),
    ))
}

/// Follow what the calls among `asked`, each with what it asks, give and what
/// the definitions they may be of take. Returns that, and for each file the
/// names it was followed by.
async fn follow_given(
    db: &Database,
    asked: &[(&StoredRef, HashSet<Asked>)],
    facts: &mut Facts,
    table: &mut SymbolTable,
    root: &Path,
) -> Result<(Followed, Vec<(String, Vec<String>)>)> {
    let mut languages: HashMap<&Asked, &str> = HashMap::new();
    for (stored, asks) in asked {
        for ask in asks {
            languages.entry(ask).or_insert(&stored.language);
        }
    }
    let mut wanted = HashSet::new();
    let mut pending = Vec::with_capacity(languages.len());
    for (&ask, &language) in &languages {
        let key = Key::asked(ask);
        key.want_names(&mut wanted);
        pending.push((key, facts.file(&ask.1, language)));
    }
    let mut asked_for: HashMap<Key, HashSet<String>> = HashMap::new();
    let receivers = follow_keys(db, pending, wanted, facts, table, root, |key, names| {
        asked_for.entry(key).or_default().extend(names);
    })
    .await?;
    let mut by_file: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (stored, asks) in asked {
        let names = by_file.entry(&stored.file_path).or_default();
        for ask in asks {
            names.extend(
                asked_for
                    .get(&Key::asked(ask))
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            );
        }
    }
    let dependents = by_file
        .into_iter()
        .map(|(file, names)| {
            let names = names.into_iter().map(str::to_string).collect();
            (file.to_string(), names)
        })
        .collect();
    let known = languages
        .into_keys()
        .filter_map(|ask| Some((ask.clone(), receivers.get(&Key::asked(ask))?.clone())))
        .collect();
    Ok((Followed { known }, dependents))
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
/// those references left the definition one of several; the lines of those
/// that did are apart from the others' (`"ambiguous_lines"`).
fn merge_lines(edges: Vec<Relationship>) -> Vec<Relationship> {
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
        let (mut certain, mut ambiguous) = (Vec::new(), kept.ambiguous_lines());
        for edge in [&*kept, &edge] {
            if edge.is_ambiguous() {
                ambiguous.extend(edge.lines());
            } else {
                certain.extend(edge.lines());
            }
        }
        let has_certain = !(kept.is_ambiguous() && edge.is_ambiguous());
        for lines in [&mut certain, &mut ambiguous] {
            lines.sort_unstable();
            lines.dedup();
        }
        ambiguous.retain(|line| !certain.contains(line));
        if let Some(fields) = kept.metadata.as_mut().and_then(|m| m.as_object_mut()) {
            if has_certain {
                fields.remove("ambiguous");
                fields.remove("candidates");
                fields.insert("lines".to_string(), serde_json::json!(certain));
                if !ambiguous.is_empty() {
                    let ambiguous = serde_json::json!(ambiguous);
                    fields.insert("ambiguous_lines".to_string(), ambiguous);
                }
            } else {
                fields.insert("lines".to_string(), serde_json::json!(ambiguous));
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
    releasing: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(source: EntityId, target: EntityId, line: u32, candidates: usize) -> Relationship {
        let mut edge = Relationship {
            source_id: source,
            target_id: target,
            relationship_type: RelationshipType::Calls,
            metadata: Some(serde_json::json!({"called_name": "add", "lines": [line]})),
        };
        edge.mark_ambiguous(candidates);
        edge
    }

    /// The calls a source makes to one definition make one edge, on all their
    /// lines; it is ambiguous only when each call left the definition one of
    /// several. Calls to another definition make an edge of their own.
    #[test]
    fn the_references_to_one_definition_make_one_edge_on_all_their_lines() {
        let [caller, add, other] = [(); 3].map(|()| EntityId::new_v4());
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

        let merged = merge_lines(vec![
            call(caller, add, 9, 2),
            call(caller, add, 4, 1),
            call(caller, add, 7, 2),
            call(caller, add, 4, 2),
        ]);
        assert_eq!(merged.len(), 1);
        assert!(!merged[0].is_ambiguous(), "one call was certain");
        assert_eq!(merged[0].lines(), [4]);
        assert_eq!(merged[0].ambiguous_lines(), [7, 9]);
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
