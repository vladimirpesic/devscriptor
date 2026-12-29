//! The comments above a definition: read in every language as its programs
//! write them, without their marks, and found by a search for what they say.

use std::collections::BTreeMap;
use std::path::Path;

use devscriptor_core::parser::parse_content_sync;

/// The documentation of each entity of `source`, by its name.
fn documented(language: &str, source: &str) -> BTreeMap<String, String> {
    let parsed = parse_content_sync(source, language, Path::new("cart.txt")).unwrap();
    parsed
        .entities
        .iter()
        .filter_map(|entity| Some((entity.name().to_string(), entity.docstring()?.to_string())))
        .collect()
}

/// Names, and what they are documented as.
type Documented = &'static [(&'static str, &'static str)];

/// Each language, a program, and what its definitions are documented as.
const PROGRAMS: &[(&str, &str, Documented)] = &[
    (
        "php",
        r"<?php
/**
 * A customer's basket.
 */
final class Cart
{
    /**
     * Sums the prices of all lines.
     *
     * @param Line[] $lines the lines
     */
    #[Pure]
    public function total(array $lines): int { return 0; }

    // Forgets every line.
    private function clear(): void {}
}
",
        &[
            ("Cart", "A customer's basket."),
            (
                "total",
                "Sums the prices of all lines.\n\n@param Line[] $lines the lines",
            ),
            ("clear", "Forgets every line."),
        ],
    ),
    (
        "java",
        r"package shop;

/** A customer's basket. */
@Entity
public class Cart {
    /**
     * Sums the prices of all lines.
     */
    @Override
    @Deprecated
    public int total() { return 0; }

    int count; // how many lines
    void clear() {}
}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
        ],
    ),
    (
        "rust",
        r"//! The shop.

/// A customer's basket.
#[derive(Debug)]
pub struct Cart;

impl Cart {
    /// Sums the prices of all lines.
    ///
    /// # Errors
    /// None.
    #[must_use]
    pub fn total(&self) -> u32 { 0 }
}

/// What tests share.
mod support {
    //! Not of `helper`.
    fn helper() {}
}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines.\n\n# Errors\nNone."),
            ("support", "What tests share."),
        ],
    ),
    (
        "javascript",
        r"/** Sums the prices of all lines. */
export const total = (lines) => lines.length;

/**
 * Forgets every line.
 */
// eslint-disable-next-line no-unused-vars
function clear() {}

const api = {
  // Adds a line.
  add: function () {},
};
",
        &[
            ("total", "Sums the prices of all lines."),
            ("clear", "Forgets every line."),
            ("add", "Adds a line."),
        ],
    ),
    (
        "typescript",
        r"/** A customer's basket. */
@Injectable()
export class Cart {
  lines: Line[]
  /** Sums the prices of all lines. */
  @Memoize()
  total(): number { return 0 }
}

/** What can be bought. */
export interface Line { price: number }

/** How it is paid. */
export type Payment = 'cash' | 'card';

/** Forgets every line. */
export default function clear(): void {}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
            ("Line", "What can be bought."),
            ("Payment", "How it is paid."),
            ("clear", "Forgets every line."),
        ],
    ),
    (
        "tsx",
        "/** Shows the basket. */\nexport function Basket() { return <div/>; }\n",
        &[("Basket", "Shows the basket.")],
    ),
    (
        "go",
        r"// Copyright 2026 The Shop.
package shop

// Cart is a customer's basket.
type Cart struct{}

type (
	// Line is what can be bought.
	Line struct{}
)

// Total sums the prices of all lines.
//
//	c.Total()
//
//go:noinline
func (c *Cart) Total() int { return 0 }
",
        &[
            ("Cart", "Cart is a customer's basket."),
            ("Line", "Line is what can be bought."),
            (
                "Total",
                "Total sums the prices of all lines.\n\n\tc.Total()",
            ),
        ],
    ),
    (
        "c_sharp",
        r#"namespace Shop;

/// <summary>
/// A customer's basket.
/// </summary>
[Serializable]
public class Cart
{
    /// <summary>Sums the prices of <see cref="Line"/>s.</summary>
    /// <param name="rate">The tax, &gt; 0.</param>
    [HttpGet]
    public int Total(int rate) { return 0; }
}
"#,
        &[
            ("Cart", "A customer's basket."),
            ("Total", "Sums the prices of Lines.\nrate: The tax, > 0."),
        ],
    ),
    (
        "vb_net",
        r"''' <summary>A customer's basket.</summary>
Public Class Cart
    ' Sums the prices of all lines.
    Public Function Total() As Integer
        Return 0
    End Function
End Class
",
        &[
            ("Cart", "A customer's basket."),
            ("Total", "Sums the prices of all lines."),
        ],
    ),
    (
        "fsharp",
        r"module Shop

/// A customer's basket.
type Cart = { Lines: int list }

/// <summary>Sums the prices of all lines.</summary>
let total cart = List.sum cart.Lines
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
        ],
    ),
    (
        "c",
        r"/* Copyright 2026 The Shop. */
/* A customer's basket. */
typedef struct { int lines; } Cart;

/*
 * Sums the prices of all lines.
 */
static int
total(const Cart *cart) { return 0; }
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
        ],
    ),
    (
        "cpp",
        r"/// A customer's basket.
template <typename T>
class Cart {
public:
  //! Sums the prices of all lines.
  [[nodiscard]] int total() { return 0; }
  void clear() {} ///< Forgets every line.
  void add() {}
};

/*! Pays for it. */ int pay() { return 0; }
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
            ("pay", "Pays for it."),
        ],
    ),
    (
        "cuda",
        "/** Sums the prices of all lines. */\n__global__ void total(int *lines) {}\n",
        &[("total", "Sums the prices of all lines.")],
    ),
    (
        "objc",
        r"/// A customer's basket.
@implementation Cart
/** Sums the prices of all lines. */
- (int)total { return 0; }
@end
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
        ],
    ),
    (
        "python",
        r#"# Sums the prices of all lines.
@cached
def total(lines):
    """Not above it."""
    return 0


class Cart:
    # Forgets every line.
    def clear(self):
        pass
"#,
        &[
            ("total", "Sums the prices of all lines."),
            ("clear", "Forgets every line."),
        ],
    ),
    (
        "ruby",
        r"# frozen_string_literal: true

# What the shop sells.
module Shop
  # A customer's basket.
  class Cart
    # Sums the prices of all lines.
    #
    # @return [Integer]
    def total
      0
    end
  end
end
",
        &[
            ("Shop", "What the shop sells."),
            ("Cart", "A customer's basket."),
            (
                "total",
                "Sums the prices of all lines.\n\n@return [Integer]",
            ),
        ],
    ),
    (
        "kotlin",
        r"package shop

/** A customer's basket. */
data class Cart(val lines: Int) {
    /**
     * Sums the prices of all lines.
     */
    @JvmStatic
    fun total(): Int = 0
}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
        ],
    ),
    (
        "scala",
        r"package shop

/** A customer's basket. */
class Cart {
  /** Sums the prices
    * of all lines.
    */
  @tailrec
  def total(): Int = 0
}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices\nof all lines."),
        ],
    ),
    (
        "swift",
        r"/// A customer's basket.
final class Cart {
    /// Sums the prices of all lines.
    /// - Returns: the sum
    @discardableResult
    func total() -> Int { 0 }
}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines.\n- Returns: the sum"),
        ],
    ),
    (
        "dart",
        r"/// A customer's basket.
@immutable
class Cart {
  /// Sums the prices of all lines.
  @override
  int total() { return 0; }
}

/// Pays for it.
void pay() {}
",
        &[
            ("Cart", "A customer's basket."),
            ("total", "Sums the prices of all lines."),
            ("pay", "Pays for it."),
        ],
    ),
    (
        "solidity",
        r"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.0;

/// @title A customer's basket.
contract Cart {
    /// @notice Sums the prices of all lines.
    function total() public view returns (uint) { return 0; }
}
",
        &[
            ("Cart", "@title A customer's basket."),
            ("total", "@notice Sums the prices of all lines."),
        ],
    ),
    (
        "sql",
        r"-- What was bought.
CREATE TABLE orders (id INT);

/* The sum of each order. */
CREATE VIEW totals AS SELECT id FROM orders;
",
        &[
            ("orders", "What was bought."),
            ("totals", "The sum of each order."),
        ],
    ),
    (
        "graphql",
        "# A customer's basket.\ntype Cart { total: Int }\n",
        &[("Cart", "A customer's basket.")],
    ),
    (
        "bash",
        r"#!/bin/bash
# Sums the prices of all lines.
total() {
  echo 0
}

# ---------------
# Forgets every line.
# ---------------
function clear {
  :
}
",
        &[
            ("total", "Sums the prices of all lines."),
            ("clear", "Forgets every line."),
        ],
    ),
    (
        "vue",
        r#"<template><p>{{ total() }}</p></template>
<script lang="ts">
/** Sums the prices of all lines. */
export function total(): number { return 0 }
</script>
"#,
        &[("total", "Sums the prices of all lines.")],
    ),
    (
        "svelte",
        r"<script>
  // Sums the prices of all lines.
  function total() { return 0 }
</script>
<p>{total()}</p>
",
        &[("total", "Sums the prices of all lines.")],
    ),
];

#[test]
fn every_language_has_its_comments_read() {
    let mut wrong = Vec::new();
    for (language, source, expected) in PROGRAMS {
        let expected: BTreeMap<String, String> = expected
            .iter()
            .map(|(name, text)| ((*name).to_string(), (*text).to_string()))
            .collect();
        let read = documented(language, source);
        if read != expected {
            wrong.push(format!("{language}: {read:#?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn only_what_is_directly_above_a_definition_is_about_it() {
    for (what, source) in [
        (
            "a blank line between",
            "/** The shop. */\n\nfunction total() {}\n",
        ),
        (
            "code between",
            "/** The rate. */\nrate();\nfunction total() {}\n",
        ),
        ("after code", "rate(); // in percent\nfunction total() {}\n"),
        ("inside it", "function total() {\n  // Nothing yet.\n}\n"),
        (
            "for a tool",
            "// eslint-disable-next-line\nfunction total() {}\n",
        ),
        ("no words", "// -----\n/** */\nfunction total() {}\n"),
        (
            "the license",
            "/* Copyright 2026. */\nfunction total() {}\n",
        ),
        (
            "the license, line by line",
            "// For the license see the file\n// that comes with this.\nfunction total() {}\n",
        ),
    ] {
        assert_eq!(documented("javascript", source), BTreeMap::new(), "{what}");
    }
    // What is on the line of a definition, and in it, is not what its comment
    // is about.
    let cart = documented(
        "typescript",
        "/** A basket. */\nclass Cart { total() { return 0 } }\n",
    );
    assert_eq!(cart, BTreeMap::from([("Cart".into(), "A basket.".into())]));
}

/// A declaration can make two definitions, and its comment is about both; what
/// is in one of them is not what it is about.
#[test]
fn one_comment_documents_all_that_its_declaration_makes() {
    for (language, source, expected) in [
        (
            "c",
            "/* A basket. */\ntypedef struct cart { int lines; } Cart;\n",
            vec!["Cart", "cart"],
        ),
        (
            "java",
            "class Lines {\n  /** By price. */\n  static final Order BY_PRICE = (a, b) -> a - b;\n}\n",
            vec!["BY_PRICE", "BY_PRICE"],
        ),
        (
            "cpp",
            "// A basket.\nstruct Cart { using type = int; };\n",
            vec!["Cart"],
        ),
    ] {
        let parsed = parse_content_sync(source, language, Path::new("cart.txt")).unwrap();
        let mut names: Vec<&str> = parsed
            .entities
            .iter()
            .filter(|entity| entity.docstring().is_some())
            .map(|entity| entity.name())
            .collect();
        names.sort_unstable();
        assert_eq!(names, expected, "{language}");
    }
}

#[test]
fn a_comment_keeps_its_layout_and_loses_what_is_drawn() {
    let total = |comment: &str| {
        let source = format!("{comment}\nint total(void) {{ return 0; }}\n");
        documented("c", &source).remove("total").unwrap()
    };
    for (comment, text) in [
        ("// One\n//\n//\n//   two\n// three", "One\n\n  two\nthree"),
        ("/* One\n   two\n     three */", "One\ntwo\n  three"),
        ("/**\n * One:\n *   - two\n **/", "One:\n  - two"),
        (
            "/* One\n * two\n three\n * four */",
            "One\ntwo\nthree\nfour",
        ),
        ("// The parts\n/** One */", "One"),
        ("/** The parts */\n/** One */\n// two", "One\ntwo"),
        ("// The parts\n/// One\n/// two", "One\ntwo"),
        ("/**********\n * One two\n *********/", "One two"),
        ("//////////\n// One /////\n//////////", "One /////"),
        ("// ===== One =====", "One"),
        ("/*********/\n/* One */\n/*********/", "One"),
        ("/*\r\n * One\r\n * two\r\n */\r", "One\ntwo"),
        ("/* Größe, цена, 価格\n * 数 */", "Größe, цена, 価格\n数"),
    ] {
        assert_eq!(total(comment), text, "{comment}");
    }
}

/// An answer that names many definitions says one line of each.
#[test]
fn a_summary_is_the_first_paragraph_on_one_line() {
    let summary = |comment: &str| {
        let source = format!("{comment}\nint total(void) {{ return 0; }}\n");
        let parsed = parse_content_sync(&source, "c", Path::new("cart.c")).unwrap();
        parsed.entities[0].doc_summary()
    };
    assert_eq!(
        summary("/**\n * Sums the prices\n * of all lines.\n *\n * @return the sum\n */")
            .as_deref(),
        Some("Sums the prices of all lines.")
    );
    let long = summary(&format!("// {}", "é".repeat(201))).unwrap();
    assert_eq!(long, format!("{}…", "é".repeat(200)));
    assert_eq!(summary(""), None);
}
