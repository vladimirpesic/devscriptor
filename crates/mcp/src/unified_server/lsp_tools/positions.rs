//! Where a tool's symbol is: the identifier at a line, a name looked up in the
//! index, and the column the language server counts it in.

use super::*;

/// The error for an `item` that is not the one the preparing call returned.
#[cfg(feature = "lsp")]
pub(super) fn invalid_item(error: &serde_json::Error, prepared_by: &str) -> McpError {
    McpError::invalid_params(
        format!(
            "invalid item: {error}. Pass back one of `{prepared_by}`'s `items` unchanged — \
             {{name, kind, location: {{file_path, range: {{start: {{line, character}}, end: \
             {{line, character}}}}}}}} — or leave `item` out and name the symbol: `name`, or \
             `file_path` with `line` and `character`."
        ),
        None,
    )
}

/// The error for a position the preparing call found no item at.
#[cfg(feature = "lsp")]
pub(super) fn no_item_here() -> McpError {
    McpError::invalid_params(
        "no hierarchy item at that position: name the symbol with `name`, or give the \
         position of its name",
        None,
    )
}

/// The identifier at the 0-based `line` and `character` of `file`, the
/// character counted in UTF-16 code units, as a language server counts it.
#[cfg(feature = "lsp")]
pub(super) fn identifier_at(file: &std::path::Path, line: u32, character: u32) -> Option<String> {
    let content = std::fs::read_to_string(file).ok()?;
    let chars: Vec<char> = content.lines().nth(line as usize)?.chars().collect();
    let mut units = 0;
    let at = chars
        .iter()
        .position(|c| {
            let here = units >= character as usize;
            units += c.len_utf16();
            here
        })
        .unwrap_or(chars.len());
    let in_word = |c: &char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let start = chars[..at]
        .iter()
        .rposition(|c| !in_word(c))
        .map_or(0, |i| i + 1);
    let end = chars[at..]
        .iter()
        .position(|c| !in_word(c))
        .map_or(chars.len(), |i| at + i);
    (start < end).then(|| chars[start..end].iter().collect())
}

/// A tool result as JSON, or the error the call ended in.
pub(super) fn json_result<T: serde::Serialize>(
    result: devscriptor_lsp::error::Result<T>,
) -> Result<CallToolResult, McpError> {
    match result {
        Ok(value) => Ok(CallToolResult::success(vec![
            ContentBlock::json(value).map_err(|e| {
                McpError::internal_error(format!("Failed to serialize result: {e}"), None)
            })?,
        ])),
        Err(e) => Err(McpError::internal_error(e.to_string(), None)),
    }
}

/// Characters that are part of an identifier token.
#[cfg(feature = "lsp")]
pub(super) fn is_identifier_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// The byte offset of `name` as a standalone identifier in `line`, at or after
/// the byte offset `floor`. Rejects matches that are substrings of a larger
/// identifier (so `apply_discount` does not match inside `apply_discount_v2`).
#[cfg(feature = "lsp")]
pub(super) fn identifier_column(line: &str, name: &str, floor: usize) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    let mut from = floor.min(line.len());
    while let Some(rel) = line.get(from..).and_then(|rest| rest.find(name)) {
        let at = from + rel;
        let after = at + name.len();
        let before_ok = !line[..at]
            .chars()
            .next_back()
            .is_some_and(is_identifier_char);
        let after_ok = !line[after..].chars().next().is_some_and(is_identifier_char);
        if before_ok && after_ok {
            return Some(at);
        }
        from = at + line[at..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The LSP column of the byte offset `byte` in `line`: LSP positions count
/// UTF-16 code units (the only encoding Devscriptor offers servers), while
/// the code index and [`identifier_column`] count bytes. They differ on any
/// line with non-ASCII text before the column.
#[cfg(feature = "lsp")]
pub(super) fn utf16_column(line: &str, byte: usize) -> usize {
    line.char_indices()
        .take_while(|&(i, _)| i < byte)
        .map(|(_, c)| c.len_utf16())
        .sum()
}

/// A source file's text, read as given or relative to the working directory.
#[cfg(feature = "lsp")]
pub(super) fn read_source(file_path: &str) -> Option<String> {
    std::fs::read_to_string(file_path)
        .ok()
        .or_else(|| std::fs::read_to_string(std::env::current_dir().ok()?.join(file_path)).ok())
}

/// How many lines past a definition's start to scan for its identifier, covering
/// decorators and multi-line signatures.
#[cfg(feature = "lsp")]
pub(super) const IDENTIFIER_SCAN_LINES: usize = 4;

/// Locate the identifier `name` near a definition's start, returning its
/// 0-indexed LSP `(line, character)`.
///
/// The Context Graph records a definition's *start* — the `def`/`fn`/`class`
/// keyword — not its identifier, so raw coordinates land off the symbol. Scan
/// the start line (from the keyword column, a byte offset, onward) and a few
/// following lines for the identifier itself, which is where LSP servers
/// answer.
#[cfg(feature = "lsp")]
pub(super) fn locate_identifier(
    file_path: &str,
    start_line: u32,
    start_column: u32,
    name: &str,
) -> Option<(u32, u32)> {
    let content = read_source(file_path)?;
    let lines: Vec<&str> = content.lines().collect();
    let start = start_line as usize;
    for offset in 0..IDENTIFIER_SCAN_LINES {
        let Some(line) = lines.get(start + offset) else {
            break;
        };
        let floor = if offset == 0 {
            start_column as usize
        } else {
            0
        };
        if let Some(column) = identifier_column(line, name, floor) {
            return Some(((start + offset) as u32, utf16_column(line, column) as u32));
        }
    }
    None
}

/// The definition start itself, as an LSP position, for when its identifier
/// is not found nearby. The stored column is a byte offset, converted against
/// the line when the file can be read.
#[cfg(feature = "lsp")]
pub(super) fn definition_start(file_path: &str, start_line: u32, start_column: u32) -> (u32, u32) {
    let column = read_source(file_path)
        .and_then(|content| {
            let line = content.lines().nth(start_line as usize)?;
            u32::try_from(utf16_column(line, start_column as usize)).ok()
        })
        .unwrap_or(start_column);
    (start_line, column)
}

/// Whether a stored file path satisfies a caller's file hint — exact, a path
/// suffix, or the same file name.
#[cfg(feature = "lsp")]
pub(super) fn path_hint_matches(stored: &str, hint: &str) -> bool {
    fn base(p: &str) -> &str {
        p.rsplit(['/', '\\']).next().unwrap_or(p)
    }
    stored == hint || stored.ends_with(hint) || base(stored) == base(hint)
}

/// The separators a qualified name is written with: a path (`Order::new`), a
/// member (`SettingStore.load`, `state.clear`) or a pointer's member
/// (`node->next`).
#[cfg(feature = "lsp")]
const QUALIFIERS: [&str; 3] = ["::", "->", "."];

/// A symbol's name as a caller writes it: the name alone, or qualified by
/// what it belongs to or is reached through — `SettingStore.load`,
/// `Order::new`, `state.clear` — the last part being the symbol.
#[cfg(feature = "lsp")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SymbolName<'a> {
    /// The symbol itself: `load` in `SettingStore.load`.
    pub(super) base: &'a str,
    /// What it is qualified with, as written: `SettingStore`, `self.state`;
    /// `None` for a name alone.
    pub(super) qualifier: Option<&'a str>,
}

#[cfg(feature = "lsp")]
impl<'a> SymbolName<'a> {
    /// `name` split at its last separator ([`QUALIFIERS`]).
    pub(super) fn parse(name: &'a str) -> Self {
        let cut = QUALIFIERS
            .iter()
            .filter_map(|sep| name.rfind(sep).map(|at| (at, sep.len())))
            .max_by_key(|&(at, _)| at);
        match cut {
            Some((at, len)) if at > 0 && at + len < name.len() => Self {
                base: &name[at + len..],
                qualifier: Some(&name[..at]),
            },
            _ => Self {
                base: name,
                qualifier: None,
            },
        }
    }

    /// The part of the qualifier next to the symbol: `SettingStore` in
    /// `store.SettingStore.load`, `state` in `self.state.clear`.
    pub(super) fn owner(&self) -> Option<&'a str> {
        self.qualifier.and_then(last_part)
    }
}

/// The last part of a qualifier as written — `state` in `self.state`,
/// `Order` in `crate::Order::` — or `None` when it is empty.
#[cfg(feature = "lsp")]
pub(super) fn last_part(qualifier: &str) -> Option<&str> {
    let qualifier = qualifier.strip_suffix("::").unwrap_or(qualifier);
    let from = QUALIFIERS
        .iter()
        .filter_map(|sep| qualifier.rfind(sep).map(|at| at + sep.len()))
        .max()
        .unwrap_or(0);
    Some(&qualifier[from..]).filter(|part| !part.is_empty())
}

/// The type an entity is a member of, where the index records one: a
/// method's class, a nested enum's or a class constant's.
#[cfg(feature = "lsp")]
fn owner_of(entity: &devscriptor_core::entities::Entity) -> Option<&str> {
    use devscriptor_core::entities::Entity;
    match entity {
        Entity::Function(f) => f.parent_class.as_deref(),
        Entity::Enum(e) => e.parent_class.as_deref(),
        Entity::Constant(c) => c.parent_class.as_deref(),
        _ => None,
    }
}

/// The entity among `candidates` that `entity_type` names, else the first.
#[cfg(feature = "lsp")]
fn prefer_type<'a>(
    candidates: &[&'a devscriptor_core::entities::Entity],
    entity_type: Option<&str>,
) -> Option<&'a devscriptor_core::entities::Entity> {
    candidates
        .iter()
        .find(|e| entity_type.is_some_and(|t| e.entity_type().eq_ignore_ascii_case(t)))
        .or_else(|| candidates.first())
        .copied()
}

/// Whether a line, trimmed, is a comment in the languages the index reads:
/// a name found in one is not the code's.
#[cfg(feature = "lsp")]
pub(super) fn is_comment_line(line: &str) -> bool {
    let line = line.trim_start();
    ["//", "/*", "*", "#"]
        .iter()
        .any(|start| line.starts_with(start))
        && !line.starts_with("#[")
        && !line.starts_with("#define")
}

/// The byte offset of `symbol` on `line` as the code writes it: after its
/// qualifier and a separator when it has one (`state.clear`, the qualifier
/// standing alone on its left), else as a standalone identifier.
#[cfg(feature = "lsp")]
pub(super) fn symbol_column(line: &str, symbol: SymbolName<'_>, qualified: bool) -> Option<usize> {
    let Some(qualifier) = symbol.qualifier.filter(|_| qualified) else {
        return identifier_column(line, symbol.base, 0);
    };
    let mut from = 0;
    while let Some(at) = identifier_column(line, symbol.base, from) {
        let before = &line[..at];
        let written = QUALIFIERS.iter().any(|sep| {
            before.strip_suffix(sep).is_some_and(|rest| {
                rest.strip_suffix(qualifier)
                    .is_some_and(|left| !left.chars().next_back().is_some_and(is_identifier_char))
            })
        });
        if written {
            return Some(at);
        }
        from = at + symbol.base.len();
    }
    None
}

/// Where `symbol` occurs in the code of `text`, at or after the 0-based line
/// `from_line`: its 0-based line and UTF-16 column. A comment line is passed
/// over.
#[cfg(feature = "lsp")]
pub(super) fn occurrence_in_text(
    text: &str,
    symbol: SymbolName<'_>,
    qualified: bool,
    from_line: usize,
) -> Option<(u32, u32)> {
    text.lines()
        .enumerate()
        .skip(from_line)
        .filter(|(_, line)| !is_comment_line(line))
        .find_map(|(number, line)| {
            let column = symbol_column(line, symbol, qualified)?;
            Some((
                u32::try_from(number).ok()?,
                u32::try_from(utf16_column(line, column)).ok()?,
            ))
        })
}

/// The first of `uses` — `(file, 1-based line, qualifier)` from the index —
/// whose line on disk still holds `symbol`, written with its qualifier when
/// `qualified`: its file, 0-based line and UTF-16 column.
#[cfg(feature = "lsp")]
fn occurrence_in_uses<'u>(
    uses: impl IntoIterator<Item = &'u (String, u32, Option<String>)>,
    symbol: SymbolName<'_>,
    qualified: bool,
) -> Option<(String, u32, u32)> {
    uses.into_iter().find_map(|(file, line, _)| {
        let text = read_source(file)?;
        let index = usize::try_from(line.checked_sub(1)?).ok()?;
        let text_line = text.lines().nth(index)?;
        let column = symbol_column(text_line, symbol, qualified)?;
        Some((
            file.clone(),
            u32::try_from(index).ok()?,
            u32::try_from(utf16_column(text_line, column)).ok()?,
        ))
    })
}

/// The file a caller's `file_path` hint names, when it is on disk as given or
/// below the working directory.
#[cfg(feature = "lsp")]
fn hinted_file_on_disk(hint: &str) -> Option<String> {
    let given = std::path::Path::new(hint);
    let path = if given.is_absolute() {
        given.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(given)
    };
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

/// The entities named `name`, else — for a qualified name — those named its
/// symbol, and where the code refers to the symbol (in the files `file_hint`
/// matches, when given), each from an index current for its file. `on_disk`,
/// the hinted file found on disk, is brought up to date with them: a symbol
/// just written there is then indexed. Without a file named, fewer references
/// are read: only the first that still holds the name is used.
#[cfg(feature = "lsp")]
async fn lookup(
    state: &crate::server::DevscriptorServerState,
    name: &str,
    symbol: SymbolName<'_>,
    file_hint: Option<&str>,
    on_disk: Option<&str>,
) -> Result<
    (
        Vec<devscriptor_core::entities::Entity>,
        Vec<(String, u32, Option<String>)>,
    ),
    McpError,
> {
    let failed = |e: devscriptor_core::error::Error| {
        McpError::internal_error(format!("symbol lookup failed for '{name}': {e}"), None)
    };
    let uses_wanted = if file_hint.is_some() { 500 } else { 20 };
    let ((candidates, uses), _) = crate::freshness::fresh_answer(state, || async move {
        let database = state.database();
        let mut candidates = database
            .get_entities_by_exact_name(name, 50)
            .await
            .map_err(failed)?;
        if candidates.is_empty() && symbol.qualifier.is_some() {
            candidates = database
                .get_entities_by_exact_name(symbol.base, 50)
                .await
                .map_err(failed)?;
        }
        let mut uses = database
            .get_uses_named(symbol.base, uses_wanted)
            .await
            .map_err(failed)?;
        if let Some(hint) = file_hint {
            uses.retain(|(file, _, _)| path_hint_matches(file, hint));
        }
        let mut files: Vec<String> = candidates
            .iter()
            .map(|candidate| candidate.file_path().to_string())
            .chain(uses.iter().map(|(file, _, _)| file.clone()))
            .chain(on_disk.map(ToString::to_string))
            .collect();
        files.sort_unstable();
        files.dedup();
        Ok(((candidates, uses), files))
    })
    .await?;
    Ok((candidates, uses))
}

/// The position of an indexed entity's identifier, as LSP counts it: near
/// its definition's start, else further down its body, else that start.
#[cfg(feature = "lsp")]
fn entity_position(entity: &devscriptor_core::entities::Entity, name: &str) -> (String, u32, u32) {
    let file_path = entity.file_path().to_string();
    let location = entity.location();
    // The Context Graph stores 1-indexed lines (`start.row + 1` in the
    // parser); LSP positions are 0-indexed. `start_column` is already
    // 0-indexed, but counts bytes; both helpers return UTF-16 columns.
    let zero_indexed_line = location.start_line.saturating_sub(1);
    let (line, character) =
        locate_identifier(&file_path, zero_indexed_line, location.start_column, name)
            .or_else(|| {
                let text = read_source(&file_path)?;
                let symbol = SymbolName {
                    base: name,
                    qualifier: None,
                };
                occurrence_in_text(&text, symbol, false, zero_indexed_line as usize)
                    .filter(|&(line, _)| line < location.end_line)
            })
            .unwrap_or_else(|| {
                definition_start(&file_path, zero_indexed_line, location.start_column)
            });
    (file_path, line, character)
}

/// The LSP position of the symbol `name`: its file, and the 0-indexed line
/// and UTF-16 column of its identifier.
///
/// `name` may be qualified (`SettingStore.load`, `state.clear`, [`SymbolName`]).
/// `file_hint`, when given, is where the symbol must be: a symbol defined in
/// another file is not taken for it. `entity_type` prefers one kind among
/// same-named symbols. In order, the name resolves to:
///
/// 1. an indexed definition (in the hinted file) that the qualifier owns,
///    its owner being its class — or, unqualified, any;
/// 2. for a qualified name, an occurrence written so, `state.clear`: in the
///    hinted file's text, else where the index records a reference made
///    through that qualifier;
/// 3. the one indexed definition of the symbol (in the hinted file), the
///    qualifier being a package, module or variable the index cannot check;
/// 4. for a name alone, any occurrence of it: in the hinted file — where the
///    index records a reference, then anywhere in its code — else where the
///    index records one. Fields, properties and variables are reached so: the
///    index holds no definition of them, but their uses.
///
/// Definitions and references are read from an index current for their files
/// ([`crate::freshness::fresh_answer`]), the hinted file included: the
/// language server reads the file on disk, and a position the index took from
/// an older version of it points at the wrong line.
#[cfg(feature = "lsp")]
pub(super) async fn symbol_position_by_name(
    state: &crate::server::DevscriptorServerState,
    name: &str,
    entity_type: Option<&str>,
    file_hint: Option<&str>,
) -> Result<(String, u32, u32), McpError> {
    let symbol = SymbolName::parse(name);
    let on_disk = file_hint.and_then(hinted_file_on_disk);
    let (candidates, uses) = lookup(state, name, symbol, file_hint, on_disk.as_deref()).await?;

    let in_hinted_file = |file: &str| file_hint.is_none_or(|hint| path_hint_matches(file, hint));
    let in_scope: Vec<_> = candidates
        .iter()
        .filter(|e| in_hinted_file(e.file_path()))
        .collect();
    let owned: Vec<_> = in_scope
        .iter()
        .copied()
        .filter(|e| {
            e.name() == name
                || symbol
                    .owner()
                    .is_none_or(|owner| owner_of(e) == Some(owner))
        })
        .collect();
    if let Some(entity) = prefer_type(&owned, entity_type) {
        return Ok(entity_position(entity, symbol.base));
    }

    // The text of the hinted file: on disk as given, or the indexed file the
    // hint names.
    let hinted_text = file_hint.and_then(|hint| {
        let path = on_disk.clone().or_else(|| {
            candidates
                .iter()
                .map(|e| e.file_path().to_string())
                .chain(uses.iter().map(|(file, _, _)| file.clone()))
                .find(|file| path_hint_matches(file, hint))
        })?;
        Some((path.clone(), read_source(&path)?))
    });
    let occurrence = |qualified: bool| match (&hinted_text, file_hint) {
        (Some((path, text)), Some(_)) => {
            occurrence_in_uses(&uses, symbol, qualified).or_else(|| {
                occurrence_in_text(text, symbol, qualified, 0)
                    .map(|(line, character)| (path.clone(), line, character))
            })
        }
        (None, Some(_)) => None,
        (_, None) => {
            let through: Vec<_> = uses
                .iter()
                .filter(|(_, _, qualifier)| {
                    !qualified || qualifier.as_deref().and_then(last_part) == symbol.owner()
                })
                .collect();
            occurrence_in_uses(through, symbol, qualified)
        }
    };

    if symbol.qualifier.is_some() {
        // The qualifier is what tells this symbol from others of its name: a
        // use of the name without it may be another's.
        if let Some(found) = occurrence(true) {
            return Ok(found);
        }
        return match in_scope.as_slice() {
            [only] => Ok(entity_position(only, symbol.base)),
            [] => Err(not_found(state, name, file_hint, hinted_text.is_some()).await),
            several => Err(not_owned(name, symbol, several)),
        };
    }
    if let Some(entity) = prefer_type(&in_scope, entity_type) {
        return Ok(entity_position(entity, symbol.base));
    }
    if let Some(found) = occurrence(false) {
        return Ok(found);
    }
    Err(not_found(state, name, file_hint, hinted_text.is_some()).await)
}

/// The error for a qualified name whose qualifier owns none of the symbol's
/// definitions, naming those it could have meant.
#[cfg(feature = "lsp")]
fn not_owned(
    name: &str,
    symbol: SymbolName<'_>,
    definitions: &[&devscriptor_core::entities::Entity],
) -> McpError {
    let listed: Vec<String> = definitions
        .iter()
        .take(5)
        .map(|e| {
            let owner = owner_of(e).map_or(String::new(), |owner| format!("{owner}."));
            format!(
                "`{owner}{}` ({}:{})",
                e.name(),
                e.file_path(),
                e.location().start_line
            )
        })
        .collect();
    McpError::invalid_params(
        format!(
            "no `{}` that `{name}` names: none belongs to `{}`, and no code writes `{name}`. \
             It is defined as {}{}. Name one of those, or pass the `file_path` it is in.",
            symbol.base,
            symbol.owner().unwrap_or_default(),
            listed.join(", "),
            if definitions.len() > listed.len() {
                format!(" and {} more", definitions.len() - listed.len())
            } else {
                String::new()
            }
        ),
        None,
    )
}

/// The error for a name found nowhere: the workspace not indexed, the hinted
/// file not found, or the name in neither the index nor that file.
#[cfg(feature = "lsp")]
async fn not_found(
    state: &crate::server::DevscriptorServerState,
    name: &str,
    file_hint: Option<&str>,
    hinted_file_found: bool,
) -> McpError {
    let position = "or give the position of an occurrence instead: `file_path` with `line` and \
                    `character`";
    let message = if state.database().get_entity_count().await.unwrap_or(0) == 0 {
        format!(
            "no symbol named '{name}': the workspace is not indexed. Run scan_codebase, {position}"
        )
    } else {
        match file_hint {
            Some(hint) if !hinted_file_found => {
                format!("no file matches `file_path` '{hint}': check the path, {position}")
            }
            Some(hint) => format!(
                "no symbol named '{name}' in {hint}: neither the index nor the file's code has \
                 it. Check the name, {position}"
            ),
            None => format!(
                "no symbol named '{name}': the index has no definition of it and no reference \
                 to it. Pass the `file_path` of a file that uses it, {position}"
            ),
        }
    };
    McpError::invalid_params(message, None)
}
