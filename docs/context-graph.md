# Devscriptor Context Graph

Long-term memory for AI coding agents.

The **Context Graph** is a persistent, queryable store of *notes* — architectural
decisions, coding standards, optimizations, failures, reflections, and general
knowledge — that an agent (or a human) records about a codebase and can recall in
later sessions. Notes can be linked to concrete code entities and to abstract
concepts, so an agent can retrieve "what do I already know about this function /
module?" alongside the structural code graph.

## Table of Contents

- [How it Works](#how-it-works)
- [Storage & Schema](#storage--schema)
- [Note Anatomy](#note-anatomy)
- [MCP Tools](#mcp-tools)
- [CLI Commands](#cli-commands)
- [Search Behavior](#search-behavior)
- [Linking Notes to Code](#linking-notes-to-code)
- [Pruning](#pruning)
- [Sharing Notes](#sharing-notes)
- [Relationship to the Code Graph](#relationship-to-the-code-graph)

## How it Works

- Notes are stored in the **same local SQLite database** as the code knowledge
  graph (`devscriptor.db` by default, or the per-user `default.db` when the MCP
  server picks its own location). They persist across sessions and processes —
  this is what makes the Context Graph *long-term* memory.
- The context tables are created automatically during database initialization;
  no separate setup step is required.
- Notes are created and queried explicitly, through the MCP tools or the
  `devscriptor context` CLI. Nothing is written to the Context Graph
  automatically during a `scan`.
- Notes stay on your machine unless you [share them](#sharing-notes) through a
  folder of your choice, and notes that come with a repository are not used until you
  [approve them](#notes-that-come-with-a-repository).

## Storage & Schema

Six tables back the Context Graph:

| Table | Purpose |
| --- | --- |
| `context_notes` | The notes themselves (title, content, type, priority, status, timestamps, tags, structured data, metadata) |
| `context_notes_fts` | FTS5 full-text index over `title`/`content`/`summary`, kept in sync by triggers |
| `context_entity_links` | Links from a note to concrete code entities (by type/id/name/file) |
| `context_concept_links` | Links from a note to abstract concepts/modules/patterns |
| `note_vectors` | The notes' embeddings for semantic search (a `vec0` table, keyed by note id, with a hash of the text each was embedded from) |
| `context_shares` | The folders that notes of this database are shared through: the projects, and the [copy](#how-it-works-underneath) of their notes |

## Note Anatomy

Each note has the following fields:

| Field | Notes |
| --- | --- |
| `note_type` | One of the types below (default `general`) |
| `title` | Short title (required) |
| `content` | Note body (required) |
| `summary` | Optional short summary |
| `author` | Defaults to `agent` |
| `priority` | Integer 1–10 (default 5); higher ranks first in search/listing |
| `status` | `active`, `superseded`, or `archived` (new notes are `active`) |
| `tags` | Optional list of strings |
| `created_at` / `updated_at` | Timestamps, set automatically |
| `effective_from` / `effective_until` | Optional validity window |
| `structured_data` / `metadata` | Optional JSON blobs |
| `project` | The project the note is of, set automatically: the scanned one that holds a file it links, else the one it was written in (the server's workspace, the CLI's working directory) |
| `uid` | An id that is the same wherever the note is shared; none before |

### Note types

There are **9** note types:

| Type | Meaning |
| --- | --- |
| `adr` | Architecture Decision Record |
| `standard` | Coding standard or convention |
| `optimization` | Performance optimization record |
| `failure` | Failure or mistake record |
| `practice` | Best-practice documentation |
| `reflection` | Reflection or retrospective |
| `general` | General knowledge note (default) |
| `file_description` | Description of a file's contents |
| `modification` | Code modification record |

## MCP Tools

The Context Graph exposes **5** of the 33 core MCP tools. (The **9** above is the
number of note *types*, not tools.) Parameters marked `*` are required.

| Tool | Parameters | Description |
| --- | --- | --- |
| `add_context_note` | `note_type`\*, `title`\*, `content`\*, `summary`, `tags`, `priority` (5), `author` (`agent`), `related_entities`, `related_concepts` | Create a note, optionally linked to code |
| `search_context` | `query`\*, `top_k` (10), `search_type` (`keyword`), `note_type`, `status`, `min_priority`, `max_content_length` (500) | Keyword / semantic / hybrid search over notes |
| `get_related_context` | `entity_type`\*, `entity_name`, `file_path`, `max_content_length` (300) | Retrieve notes linked to an entity |
| `prune_context` | `max_age_days` (90), `max_notes`, `dry_run` (`true`) | Archive old and/or surplus notes |
| `get_context_statistics` | *(none)* | Totals, counts by type, average priority, and the folders notes are shared through (`shared_through`) |

**`add_context_note` example (with an entity link):**

```json
{
  "note_type": "adr",
  "title": "Use rustls instead of OpenSSL",
  "content": "All HTTPS goes through rustls with webpki-roots so the binary has no OpenSSL dependency.",
  "tags": ["tls", "dependencies"],
  "priority": 8,
  "related_entities": [
    { "entity_type": "function", "entity_name": "build_http_client", "file_path": "src/net.rs" }
  ]
}
```

Each `related_entities` item requires `entity_type`; `entity_id`, `entity_name`,
`file_path`, and `link_type` (default `references`) are optional. Each
`related_concepts` item requires `concept_type` and `concept_name`; `concept_path`
and `link_type` (default `references`) are optional. An item with another key
(`name` for `entity_name`), one that is no object (a bare name), or one without
its required keys is refused, naming the keys a link takes, and no note is
stored: kept, it would link the note to no entity in particular.

**`search_context` example (hybrid + filter):**

```json
{ "query": "auth token verification", "search_type": "hybrid", "note_type": "adr", "top_k": 5 }
```

**`get_related_context` example (narrowed to one symbol):**

```json
{ "entity_type": "function", "entity_name": "verify_token", "file_path": "src/auth.rs" }
```

`entity_name` matches the linked entity's name exactly; `file_path` matches as a
substring, so a relative fragment matches an absolute stored path. `/` and `\`
count as the same separator, so a link made on Windows is found from Linux or
macOS and the reverse. Supplying both ANDs them. Omitting both returns every note linked to that entity **type**.

## CLI Commands

```bash
devscriptor context <SUBCOMMAND>
```

| Subcommand | Description |
| --- | --- |
| `add --title <T> --content <C> [--note-type <TYPE>] [--entities <UUIDs>] [--entity-type <TYPE>]` | Add a note (optionally linked to entities). `--note-type` defaults to `general`, `--entity-type` to `function`, `--entities` is a comma-separated list. |
| `list [--limit <N>] [--offset <N>]` | List notes (defaults: limit 20, offset 0). |
| `search <QUERY> [--limit <N>]` | Keyword search, as `search_context`'s `keyword` strategy (default limit 10). |
| `show <ID>` | Show a single note by ID. |
| `delete <ID>` | Delete a note by ID. |
| `prune [--max-age-days <N>] [--dry-run]` | Archive active notes not updated in N days (default 90), and delete notes archived for more than twice that. |
| `entity <ENTITY_TYPE>` | List notes linked to a given entity type. |
| `concept <CONCEPT>` | List notes linked to a concept. |
| `share [<FOLDER>] [--project <DIR>] [--all] [--yes \| --dry-run]` | [Share](#sharing-notes) a project's notes through a folder, `.devscriptor/notes` in the project by default. Asks before it uses notes that the folder holds; `--dry-run` only shows them. |
| `unshare [<FOLDER or DIR>]` | Stop sharing through a folder, or a project's notes (default: the project in the working directory). |
| `sync` | Exchange shared notes now, and say what that did. |

> The CLI `prune` exposes only `--max-age-days` and `--dry-run`. The `max_notes`
> cap is available through the MCP `prune_context` tool.

## Search Behavior

The `search_context` MCP tool supports three strategies via `search_type`:

- **`keyword`** (default) — full-text search (FTS5) for the query's words over
  each note's `title`, `content` and `summary`, ranked by BM25, then `priority`,
  then recency; `relevance_score` is each match's share of the best one's BM25
  score, so the best match scores 1.0. When no note contains the words, it
  falls back to a case-insensitive substring match of the whole query over
  `title` and `content`, which still finds part of a word: the matches come by
  `priority`, then recency, and score 1.0 for a match in the title, 0.7 in the
  content.
- **`semantic`** — vector similarity: each note is embedded from its title,
  summary and content, and the notes nearest the embedded query come first,
  scored by cosine similarity. A note is embedded on the first search after it
  is added or changed, and its vector goes with it when it is deleted. Requires
  an embedding service; falls back to full-text search when the query cannot be
  embedded.
- **`hybrid`** — runs keyword and semantic in parallel and fuses the results
  with Reciprocal Rank Fusion (RRF); the best fused match scores 1.0. **Prefer
  `hybrid` for recall.**

Optional `note_type`, `status`, and `min_priority` filters narrow the results.
`max_content_length` (default 500) truncates each result's `content`.

> The `devscriptor context search` CLI performs keyword search. The
> `search_type` strategies are exposed through the MCP `search_context` tool.

Retrieval by association is also available:

- `get_related_context` / `context entity <TYPE>` returns notes whose
  entity-links match the given entity **type**, optionally narrowed by
  `entity_name` and `file_path`.
- `context concept <NAME>` returns notes linked to a named concept.

## Linking Notes to Code

A note can carry two kinds of links:

- **Entity links** (`context_entity_links`) — to concrete code entities,
  captured by entity type, optional id/name, and file path. Create them via the
  `related_entities` array of `add_context_note`, or the CLI
  `devscriptor context add --entities <UUIDs> --entity-type <TYPE>`.
- **Concept links** (`context_concept_links`) — to abstract concepts, modules,
  or architectural patterns (the `related_concepts` array of `add_context_note`).

Links let an agent later ask "what notes relate to this entity / concept?" via
`get_related_context` and the `entity` / `concept` CLI subcommands.

## Pruning

Pruning ages out stale knowledge by setting notes to `archived`. Archived notes
still appear in searches (the `status` filter separates them) until they are
deleted. Two independent limits apply:

- **`max_age_days`** (default 90) — active notes not updated within the window
  are archived. Notes that have stayed archived, untouched, for more than *twice*
  the window are then deleted (archiving counts as an update, so a note archived
  today is deleted no sooner than twice the window from today).
- **`max_notes`** — caps how many **active** notes are retained. Surplus notes
  are archived lowest-first by `priority DESC, updated_at DESC`, so the
  highest-priority and most recently touched notes survive. Omit for no cap.

`prune_context` defaults to `dry_run: true` — run it first to preview, then set
`dry_run: false` to apply.

```json
{ "max_age_days": 180, "max_notes": 500, "dry_run": true }
```

## Sharing Notes

A team, or one person with several machines, can work with the same notes. They go
through a folder that everyone reaches: in the repository, committed with the code; on a
network drive; or in one that a file synchronizer keeps in step (Syncthing, Nextcloud,
Dropbox, …). Devscriptor needs no server or account for it and makes no network call: it
reads and writes files in that folder.

```bash
# In the project, once on each machine
devscriptor context share                        # through .devscriptor/notes in the repository
devscriptor context share /mnt/team/shop-notes   # or through a folder of your choice
```

The folder is new or empty the first time, and the same one for everyone after that. In
the repository it is committed, pushed and pulled like the code: the files in it never
conflict.

From then on the notes of the project are exchanged whenever they are used: the `context`
commands and the MCP tools read what the others wrote before they answer, and hand over
what they change. A tool looks at the folder at most every 10 seconds and waits for it at
most 2, so a slow drive does not hold up an agent. `devscriptor context sync` does it at
once, which is useful before a commit and after a pull.

What you share is said once for the machine, in
`<config>/devscriptor/shared-notes.json`, and every database that holds the project
follows it, without a restart: the project's `devscriptor.db`, the per-user `default.db`
in which the MCP server keeps the notes of agents, and any made later. `share`, `unshare`
and `sync` cover those two at once, and need neither to exist.

### Notes that come with a repository

A repository you clone can bring notes in `.devscriptor/notes`. Agents read notes as
knowledge about the project, so Devscriptor uses none of them until you say so: the
`context` commands say on stderr that they are there, and `search_context`,
`get_related_context` and `get_context_statistics` in a `notice`, which quotes nothing of
them.

```bash
devscriptor context share --dry-run   # show the notes the folder holds; use and share nothing
devscriptor context share             # show their titles, ask, then use and share them
```

`share` asks for every folder that holds notes when you begin to share through it, wherever
it is. Where nobody can answer, it fails, unless `--yes` answers in advance. No MCP tool can
approve them. Control characters and characters that hide or reorder text are spelled out
(`\u{202e}`), so what you read is what an agent would.

Approving a folder approves what is written to it later, too, by whoever can: with a pull,
or with the checkout of a branch that someone else wrote.

### What is shared

- **The notes of one project**, with their links, in every status. A database can
  hold several projects, and each is shared, or not, on its own. Notes that do not
  say which project they are of are shared when the database holds that project only
  or when they link one of its files; `share` counts the rest, and `--all` shares them.
- **File paths relative to the project**, so that a link leads to the right file in
  everyone's checkout. The path of a file outside it is shared as it is.
- **Not the code index**, nor embeddings: each machine has the index of its own
  checkout, which differs with every branch and edit. A note that arrives is embedded
  when a semantic search needs it.

### What happens to changes

Notes can be written on any machine at any time, also without a connection. When the
files meet, everyone ends with the same notes, in whatever order they arrive:

- Each column is merged by itself: one person raises a note's priority, another
  archives it, and both hold.
- Of two changes to the same column, one takes the place of the other, the same one
  everywhere.
- A note deleted anywhere is deleted everywhere, by `delete` as by `prune`. Pruning
  archives and deletes the notes of all who share them, so agree on who does it.
- Ending it with `unshare` leaves every note where it is, here and with the others.

A database restored from a backup, or copied to another machine, deletes nothing: it
is recognized, and reads the shared notes anew. The same goes for a folder in the
repository when you check out another commit: notes that it does not have stay in the
database, and the machine writes its own to the folder again.

### Whom to share with

Whoever can write to the folder can add notes, change them and delete them, and
agents read notes as knowledge about the project: a note can mislead an agent, or
tell it to do something. Share notes only with people who may change the code itself.
The files are not encrypted, and what a note says can be read by anyone who can read
the folder. A deleted note leaves the folder when the machine that wrote it next
exchanges notes; in a repository it stays in the history.

`get_context_statistics` and `context sync` say when something is wrong: a folder that
is not there, a file that is damaged or has yet to arrive. The notes on the machine
can be used all the same.

### How it works underneath

The merge is that of [sqlite-sync](https://github.com/sqliteai/sqlite-sync), an SQLite
extension for conflict-free replicated tables that is built into Devscriptor without its
network part. It works on a *copy* of the shared notes, a small database beside the
index (`devscriptor.db-notes-<id>`), so the index itself is an ordinary one.

In the folder, `devscriptor-notes.json` marks it as one of shared notes, and each copy
has a directory in which it alone writes. A file there, `<from>-<to>-<hash>.notes`,
holds the changes between two versions of the copy and is never modified, so neither a
file synchronizer nor Git ever has two versions of one to merge. A copy with 16 files
writes one in their place. [Design decisions](decisions.md#notes-are-shared-through-a-folder)
says why it is built this way.

## Relationship to the Code Graph

The Context Graph and the code knowledge graph live in the same database but are
updated independently:

- The **code graph** is (re)built by `devscriptor scan` (incremental) or kept
  current automatically by the [real-time watcher](watcher.md).
- The **Context Graph** is updated only by explicit `add`/`prune`/`delete`
  operations, yours or, for shared notes, those of the others.

Note *content* is authored by you or an agent and is never rewritten
automatically. Entity/concept links are stored by type/name/file, so they remain
valid across re-scans as long as those names persist; manage notes explicitly as
decisions and knowledge evolve.

A search of the code through MCP (`semantic_search`, `search_entities`,
`search_functions`, `search_classes`, `fuzzy_search`) names the notes its query
matches by keyword, at most 3, in `context_notes`: an agent learns that the
Context Graph has something to say about what it looks for without asking, and
recalls those notes with `search_context`.

## Related Documentation

- [MCP server](mcp.md) — all 76 MCP tools, including the 5 Context Graph tools
- [CLI](cli.md) — the `context` CLI command
- [Architecture](architecture.md) — database schema and system design
