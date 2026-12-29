//! A [tree-sitter](https://tree-sitter.github.io/) grammar for Visual Basic
//! .NET. [`LANGUAGE`] is the parser generated from `grammar.js`.

use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_vb_dotnet() -> *const ();
}

/// The language, for a tree-sitter parser.
// SAFETY: the function is that of the parser this crate builds, which returns
// a pointer to its static `TSLanguage`.
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_vb_dotnet) };
