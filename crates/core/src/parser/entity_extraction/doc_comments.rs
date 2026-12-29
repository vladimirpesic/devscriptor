//! The comments that document a definition: those directly above it, with no
//! blank line and nothing but its decorators, attributes or template parameters
//! between.
//!
//! They are where a program says in words what a definition is for, and most of
//! what is searched for in words is said nowhere else. What the marks of the
//! comment and its layout add to that is left out.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use crate::entities::Entity;

/// The kinds of nodes that are comments.
const COMMENTS: &[&str] = &[
    "block_comment",
    "comment",
    "documentation_block_comment",
    "html_comment",
    "line_comment",
    "marginalia",
    "multiline_comment",
    "xml_doc",
];

/// The kinds of nodes that can stand between a definition and its comment, and
/// belong to the definition.
const ATTRIBUTES: &[&str] = &[
    "annotation",
    "attribute_block",
    "attribute_declaration",
    "attribute_item",
    "attribute_list",
    "attribute_specifier",
    "attributes",
    "decorator",
    "marker_annotation",
    "template_parameter_list",
];

/// How a comment that can go over several lines starts and ends.
const BLOCKS: &[(&str, &str)] = &[("/*", "*/"), ("(*", "*)"), ("<!--", "-->")];

/// How a line of a comment starts that is there for a tool, not for a reader.
const DIRECTIVES: &[&str] = &[
    "!/",
    "#endregion",
    "#region",
    "+build",
    "@formatter:",
    "@inheritdoc",
    "@phpstan-",
    "@psalm-",
    "@ts-",
    "biome-ignore",
    "c8 ignore",
    "clang-format",
    "cspell:",
    "eslint-",
    "fmt: ",
    "go:",
    "istanbul ignore",
    "jshint ",
    "ktlint-",
    "lint:",
    "mypy:",
    "nolint",
    "noqa",
    "nosonar",
    "phpcs:",
    "prettier-ignore",
    "pragma:",
    "pylint:",
    "rubocop:",
    "swiftlint:",
    "tslint:",
    "type: ignore",
    "{@inheritdoc}",
];

/// The comments of a file, and the definitions that were asked for.
pub(super) struct DocComments<'a> {
    content: &'a str,
    language: &'a str,
    /// The comments and the attributes, in the order they stand.
    pieces: Vec<Piece>,
    /// Where the definitions start that were asked for, and the name of the
    /// first at each place.
    asked: HashMap<usize, String>,
}

struct Piece {
    /// Without the end of its line, which some grammars take in.
    range: Range<usize>,
    is_comment: bool,
}

impl<'a> DocComments<'a> {
    pub(super) fn of(root: Node, content: &'a str, language: &'a str) -> Self {
        let mut pieces = Vec::new();
        let mut cursor = root.walk();
        'nodes: loop {
            let node = cursor.node();
            let is_comment = COMMENTS.contains(&node.kind());
            if is_comment || ATTRIBUTES.contains(&node.kind()) {
                let text = content.get(node.byte_range()).unwrap_or_default();
                pieces.push(Piece {
                    range: node.start_byte()..node.start_byte() + text.trim_end().len(),
                    is_comment,
                });
            } else if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'nodes;
                }
            }
        }
        Self {
            content,
            language,
            pieces,
            asked: HashMap::new(),
        }
    }

    /// What the comments above the definition `entity` at `node` say. A
    /// definition is asked for before those in it.
    pub(super) fn above(&mut self, node: Node, entity: &Entity) -> Option<String> {
        let mut at = self.start_of(node, entity.location().start_line);
        let first = self
            .asked
            .entry(at)
            .or_insert_with(|| entity.name().to_string());
        // One declaration can make two definitions, `typedef struct Cart {} *CartRef;`.
        // Others on its line are parts of it: a class's method, a parameter.
        let before = self.content.get(at..node.start_byte()).unwrap_or_default();
        if first != entity.name() && before.contains(['{', '(', '=', ':', ';']) {
            return None;
        }
        let mut comments: Vec<&str> = Vec::new();
        let mut mark = None;
        while let Some(piece) = self.piece_before(at) {
            if !piece.is_comment {
                at = self.code_from(self.line_of(piece.range.start));
                continue;
            }
            let comment = &self.content[piece.range.clone()];
            // One written for documentation is all there is to say. What stands
            // above it is the heading of a section, or about something else.
            let its_mark = documentation_mark(comment);
            if mark.is_some() && (its_mark != mark || is_block(comment)) {
                break;
            }
            mark = mark.or(its_mark);
            comments.push(comment);
            at = piece.range.start;
        }
        comments.reverse();
        let is_first = self.is_first_in_file(at);
        text_of(without_license(&comments, is_first), self.language)
    }

    /// Where the definition `node` starts, on the line `first_line`: with what
    /// stands before it on that line.
    fn start_of(&self, node: Node, first_line: u32) -> usize {
        let mut line = self.line_of(node.start_byte());
        let row = u32::try_from(node.start_position().row).unwrap_or(0);
        for _ in first_line..=row {
            line = self.line_of(line.saturating_sub(1));
        }
        // `/** The total. */ int total()`
        let mut at = self.code_from(line);
        while let Some(comment) = self.pieces[self.pieces_ending_by(at)..]
            .first()
            .filter(|piece| piece.is_comment && piece.range.start <= at)
            .filter(|piece| piece.range.end <= node.start_byte())
        {
            at = self.code_from(comment.range.end);
        }
        at
    }

    /// The comment or attribute that ends on the line before `at`, or on its
    /// line. A comment that follows code on its line is about that.
    fn piece_before(&self, at: usize) -> Option<&Piece> {
        let piece = &self.pieces[self.pieces_ending_by(at).checked_sub(1)?];
        let between = &self.content[piece.range.end..at];
        if !between.trim().is_empty() || between.matches('\n').count() > 1 {
            return None;
        }
        let start = piece.range.start;
        let follows_code = self.code_from(self.line_of(start)) < start;
        // `//!` and `/*!` are about what they are in.
        let is_inner = self.language == "rust" && self.content[start..].get(2..3) == Some("!");
        (!piece.is_comment || !follows_code && !is_inner).then_some(piece)
    }

    /// How many of the pieces end at `at` or before.
    fn pieces_ending_by(&self, at: usize) -> usize {
        self.pieces.partition_point(|piece| piece.range.end <= at)
    }

    fn line_of(&self, at: usize) -> usize {
        self.content[..at].rfind('\n').map_or(0, |end| end + 1)
    }

    /// The first byte from `at` on that is no white space.
    fn code_from(&self, at: usize) -> usize {
        let rest = &self.content[at..];
        at + (rest.len() - rest.trim_start().len())
    }

    fn is_first_in_file(&self, at: usize) -> bool {
        let before = self.content[..at].trim();
        before.is_empty() || before == "<?php"
    }
}

/// The mark of `comment` when it is one that is written for documentation, not
/// a rule that is drawn: `/********/`, `//////////`.
fn documentation_mark(comment: &str) -> Option<&'static str> {
    let is_rule = comment.starts_with("////")
        || is_block(comment) && !comment.contains(char::is_alphanumeric);
    ["/**", "/*!", "///"]
        .into_iter()
        .find(|mark| !is_rule && comment.starts_with(mark))
}

/// Whether `comment` goes to a closing mark, not to the end of its line.
fn is_block(comment: &str) -> bool {
    BLOCKS.iter().any(|(opened, _)| comment.starts_with(opened))
}

/// `comments` without the notice of its license that a file starts with.
fn without_license<'a>(comments: &'a [&'a str], is_first: bool) -> &'a [&'a str] {
    let notice = comments
        .iter()
        .rposition(|comment| {
            let comment = comment.to_lowercase();
            ["copyright", "spdx-", "license"]
                .iter()
                .any(|word| comment.contains(word))
        })
        .filter(|_| is_first);
    let Some(last) = notice else {
        return comments;
    };
    // Written line by line, it goes on to the end of its paragraph.
    let rest = comments[last..]
        .iter()
        .take_while(|comment| !is_block(comment) && comment.contains(char::is_alphanumeric))
        .count();
    &comments[last + rest.max(1)..]
}

/// What `comments` say, one after the other; none when that is nothing.
fn text_of(comments: &[&str], language: &str) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in comments.iter().flat_map(|comment| lines_of(comment)) {
        let start = line.trim_start().to_lowercase();
        if DIRECTIVES.iter().any(|tool| start.starts_with(tool)) {
            continue;
        }
        let line = without_rules(&line);
        // One blank line between paragraphs, and none before the first.
        if !line.is_empty() || lines.last().is_some_and(|last| !last.is_empty()) {
            lines.push(line.to_string());
        }
    }
    let mut text = lines.join("\n");
    if matches!(language, "c_sharp" | "fsharp" | "vb_net") && text.contains("</") {
        text = without_xml(&text);
    }
    let text = text.trim();
    text.contains(char::is_alphanumeric)
        .then(|| text.to_string())
}

/// The lines of `comment` without its marks.
fn lines_of(comment: &str) -> Vec<String> {
    let block = BLOCKS.iter().find_map(|(opened, closed)| {
        let text = comment.strip_prefix(opened)?;
        Some(text.strip_suffix(closed).unwrap_or(text))
    });
    let Some(block) = block else {
        return comment
            .lines()
            .map(|line| after_mark(line.trim()))
            .collect();
    };
    let mut lines: Vec<&str> = block
        .trim_start_matches(['*', '!'])
        .trim_end_matches('*')
        .lines()
        .collect();
    // Under the first line most have a star, or all the indentation of the block.
    let under = lines.get_mut(1..).unwrap_or_default();
    let has_star = |line: &str| line.trim_start().starts_with('*');
    let is_blank = |line: &str| line.trim().is_empty();
    let stars = under.iter().filter(|line| has_star(line)).count();
    let others = under
        .iter()
        .filter(|line| !has_star(line) && !is_blank(line))
        .count();
    if stars > others {
        for line in under.iter_mut() {
            let text = line.trim_start();
            *line = text.strip_prefix('*').unwrap_or(line);
        }
    }
    let indentation = under
        .iter()
        .filter(|line| !is_blank(line))
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    for line in under {
        *line = line.get(indentation..).unwrap_or_default();
    }
    if let Some(first) = lines.first_mut() {
        *first = first.trim_start();
    }
    lines
        .into_iter()
        .map(|line| line.trim_end().to_string())
        .collect()
}

/// `line`, one of a comment that goes to the end of the line, without the mark
/// that starts it.
fn after_mark(line: &str) -> String {
    let text = match line.chars().next() {
        Some('/') => line.trim_start_matches('/').trim_start_matches(['!', '<']),
        Some(mark @ ('#' | '-' | '\'')) => line.trim_start_matches(mark),
        // VB.NET's other mark.
        _ => match line.split_at_checked(3) {
            Some((mark, text)) if mark.eq_ignore_ascii_case("rem") => text,
            _ => line,
        },
    };
    text.strip_prefix(' ').unwrap_or(text).to_string()
}

/// `line` without the rule drawn on it, or around its text.
fn without_rules(line: &str) -> &str {
    let is_rule = |c: char| matches!(c, '-' | '=' | '*' | '#' | '~' | '_' | '+' | '/');
    let drawn = |text: &str| text.chars().take_while(|c| is_rule(*c)).count();
    if drawn(line.trim_start()) < 3 {
        return line;
    }
    line.trim_matches(|c| is_rule(c) || c == ' ')
}

/// `text`, written in XML, without its tags: what they name stays.
fn without_xml(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        plain.push_str(&rest[..at]);
        let tag = &rest[at + 1..];
        let end = tag
            .find('>')
            .filter(|_| tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/'));
        let Some(end) = end else {
            plain.push('<');
            rest = tag;
            continue;
        };
        // `<see cref="Cart.Total"/>`, `<param name="cart">The cart</param>`
        if let Some(named) = tag[..end].split('"').nth(1) {
            plain.push_str(named);
            if !tag[..end].ends_with('/') {
                plain.push_str(": ");
            }
        }
        rest = &tag[end + 1..];
    }
    plain.push_str(rest);
    let lines: Vec<&str> = plain
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines
        .join("\n")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
