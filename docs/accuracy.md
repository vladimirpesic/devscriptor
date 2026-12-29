# Accuracy

How much of what the code graph says is right, how much it misses, and what to do
where that matters.

- [What to expect](#what-to-expect)
- [Measurements](#measurements)
- [Where it goes wrong](#where-it-goes-wrong)
- [When it has to be exact](#when-it-has-to-be-exact)

## What to expect

Devscriptor reads links from the source text: names, imports, and the types that a file
says its values have. It runs no compiler, so it works on code that does not build, and
it can be wrong. No link is proof that a call goes there, and no missing link is proof
that nothing does.

- A link **without a mark** goes to the one definition that the source points to. In the
  projects below, 9 to 10 of 10 are right.
- A link marked **`ambiguous`** goes to one of several definitions that fit equally well.
  Most of the time it is a lead to check, not an answer: from none to 9 of 10 are right.
- Of the calls between a project's own functions, 3 of 4 to nearly all are linked.

Dead code and change impact are read from these links, so a link that is missing or
wrong shows in them. `find_dead_code` gives candidates, each with a confidence, and
`get_change_impact` what the graph shows: read the code before deleting something or
leaving out a test because of them.

## Measurements

Each project's links are compared with an index that the language's own compiler or type
checker made of the same source ([Building](building.md#accuracy) says how). A call is
counted once for each line it is on. "–" is for nothing to compare.

- **Calls** — the calls to the project's own functions that the compiler finds
- **Certain right** — of the links without a mark, those to the definition the compiler
  finds
- **Ambiguous right** — the same of the links marked ambiguous, and how many there are
- **Found** — of the project's calls, those linked to the right definition
- **Types right**, **types found** — the same two shares of the types that definitions
  use, extend and implement

### Projects that Devscriptor was not developed on

These say best what to expect of a project of your own.

| Language | Project | Calls | Certain right | Ambiguous right | Found | Types right | Types found |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| C | DaveGamble/cJSON `6d9f244` | 1,310 | 100% | 23.2% (813) | 92.6% | 100% | 98.0% |
| C++ | gabime/spdlog `c8143c8` | 2,427 | 96.5% | 73.6% (1,220) | 80.2% | 97.5% | 86.9% |
| C# | serilog/serilog `f951c20` | 983 | 98.7% | 74.5% (463) | 76.3% | 96.7% | 99.6% |
| Dart | dart-lang/core, `args` `96987ee` | 1,162 | 92.1% | 92.5% (581) | 100% | 98.9% | 78.0% |
| Go | spf13/cobra `7e34714` | 2,165 | 100% | 50.0% (126) | 100% | 100% | 100% |
| Java | apache/commons-cli `bc5e859` | 924 | 98.9% | 59.2% (27) | 97.4% | 100% | 79.9% |
| Python | pallets/click `fb0a8e1` | 755 | 97.7% | 74.1% (112) | 95.3% | 99.7% | 100% |
| Ruby | sinatra/sinatra `2e3f791` | 98 | 90.5% | 51.4% (68) | 97.9% | 70.1% | 100% |
| Rust | sharkdp/fd `5affead` | 957 | 99.6% | 47.1% (70) | 99.8% | 98.4% | 98.0% |
| TypeScript | sindresorhus/ky `1feef4d` | 147 | 99.1% | 0.0% (26) | 98.6% | 100% | 100% |

What the other index gets wrong counts against Devscriptor: most of Dart's 7.9% are
objects of classes that write no constructor, which its indexer links to nothing. An
eleventh project, koajs/koa, is not in the table because that indexer does not follow
the `require` calls of its TypeScript tests.

### Projects that Devscriptor is tested on

Its rules were worked out on these, so they show what it can do, not what is typical. A
nightly job measures them again, all but http (Dart), and fails when one gets worse.

| Language | Project | Calls | Certain right | Ambiguous right | Found | Types right | Types found |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| C | libuv | 5,731 | 99.9% | 50.4% (5,882) | 97.7% | 99.7% | 96.3% |
| C++ | fmt | 5,664 | 98.0% | 64.4% (3,226) | 94.2% | 98.1% | 93.8% |
| C# | Newtonsoft.Json | 5,960 | 98.2% | 66.6% (1,158) | 98.1% | 96.7% | 99.9% |
| Dart | http | 511 | 99.1% | 82.0% (245) | 99.0% | 100% | 93.8% |
| Go | gin | 2,961 | 99.0% | 44.8% (401) | 99.9% | 99.4% | 98.2% |
| Java | gson | 1,518 | 99.9% | 33.3% (87) | 97.3% | 100% | 100% |
| JavaScript | express | 280 | 99.6% | – | 100% | 100% | – |
| Kotlin | klaxon | 359 | 99.7% | 66.2% (74) | 97.4% | 97.7% | 100% |
| Python | flask | 315 | 98.6% | 56.2% (16) | 96.5% | 99.2% | 92.6% |
| Ruby | jekyll | 523 | 98.7% | 6.5% (122) | 99.2% | 100% | 98.1% |
| Rust | ripgrep | 8,880 | 99.2% | 26.6% (349) | 98.1% | 99.8% | 96.8% |
| Scala | scala-xml | 700 | 99.6% | 77.7% (45) | 96.5% | 96.0% | 94.3% |
| TypeScript | hono | 2,062 | 99.1% | 72.6% (1,146) | 90.3% | 99.3% | 98.3% |

### Languages without a project in the tables

Bash, CUDA, F#, GraphQL, HTML, Objective-C, PHP, Solidity, SQL, Svelte, Swift, VB.NET
and Vue are checked on small programs written for the purpose, in which every link is
labeled by hand. Expect less of them than of the languages above.

## Where it goes wrong

- **A value whose type the source does not say.** In Python, Ruby and JavaScript, a call
  of a method on it can be linked to a function of that name in the project when it is one
  of the language's own, such as Ruby's `map!` on an array.
- **Several functions of one name** that differ only in the types of their parameters, as
  in C++ and C#: the call is linked to those that fit, up to three, marked `ambiguous`.
- **What is called without being named**: through reflection, by a framework, by a name
  put together at run time, in generated code that is not in the folder.
- **Conditional code**: where a function is defined once for each platform, a call is
  linked to the definitions of other platforms too.

## When it has to be exact

A [language server](lsp.md) works from the compiler's own view of the code.
`get_references`, `get_definition`, `get_incoming_calls` and `get_implementations` ask
it. Use them before a rename, before deleting something, or where a link is marked
`ambiguous`. They need the server of the language, and some a project that builds.
