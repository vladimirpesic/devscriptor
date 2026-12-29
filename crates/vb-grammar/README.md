# A tree-sitter grammar for Visual Basic .NET

`grammar.js` is the grammar, and `src/scanner.c` what a grammar cannot say: where a line
ends its statement, where the next one goes on with a query, and how far an XML literal
goes. `src/parser.c` and `src/tree_sitter/` are generated from them. After a change to
the grammar, from this directory:

```bash
npx tree-sitter-cli@0.27.3 generate
rm src/grammar.json src/node-types.json
cargo test -p devscriptor-vb-grammar
cargo test -p devscriptor-core --test golden_corpus --test accuracy
```

The names of the nodes, and the first shape of many rules, are those of
[tree-sitter-vb-dotnet](https://github.com/CodeAnt-AI/tree-sitter-vb-dotnet), whose
license is in `LICENSE-tree-sitter-vb-dotnet`.

Two things keep the generated parser small, at some cost to the tree. A query's parts
(`Where`, `Select`, `Group … By`) are one kind of node, and nothing says which may follow
which. The line of a `Sub(…)` lambda has the statements that such lines have: calls,
assignments, `Throw`, `AddHandler`, `RaiseEvent`, and an `If` without an `Else`.
