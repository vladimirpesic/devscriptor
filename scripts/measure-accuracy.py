#!/usr/bin/env python3
"""Measure an index's links against a compiler-grade indexer's.

A SCIP index (https://github.com/scip-code/scip), as rust-analyzer, scip-go,
scip-python and others write one, says what every name in a project refers to.
This compares each `calls` edge of a Devscriptor index with it, a call line at a
time, and each `uses`, `inherits` and `implements` edge to a type:

    measure-accuracy.py PROJECT INDEX.scip INDEX.db [--min KEY=VALUE ...]

It prints one JSON object:

    certain_precision    of the calls linked to one definition, the share linked
                         to the one the compiler finds
    ambiguous_precision  the same of the links marked ambiguous, each of which is
                         one of several candidates
    recall               of the calls the compiler resolves to a function of the
                         project, the share linked to it
    type_precision       of the types linked to one definition, the share that the
                         compiler finds named in what is linked to them
    type_recall          of the project's types that the compiler finds named in
                         signatures, the share linked

with the counts behind them, and the called names behind most of the wrong
certain links. A function that calls itself is left out of the calls, as the
index links no definition to itself. A link whose line the SCIP index says nothing
of (a value of no type in Python or JavaScript), or names something it could not
find (an import of a package that is not installed), is counted as `undecided` and
in no share.

`--min` makes the command fail when a share is below a minimum
(`--min certain_precision=0.9`).
"""

import argparse
import collections
import json
import os
import re
import sqlite3
import sys

# A definition, or a declaration of one defined elsewhere (a C++ header's), in
# an occurrence's roles.
DEFINES = 0x1 | 0x40
# How far below the line its expression starts on a call's name may be: each
# step of a chained call is on a line of its own.
CHAIN_LINES = 60
# The most lines a signature is read over.
SIGNATURE_LINES = 12


def varint(data, at):
    shift = value = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        if byte < 128:
            return value, at
        shift += 7


def fields(data):
    """The fields of a protobuf message: (number, integer or bytes)."""
    at = 0
    while at < len(data):
        key, at = varint(data, at)
        kind = key & 7
        if kind == 0:
            value, at = varint(data, at)
        elif kind == 2:
            size, at = varint(data, at)
            value = data[at : at + size]
            at += size
        elif kind in (1, 5):
            size = 8 if kind == 1 else 4
            value = data[at : at + size]
            at += size
        else:
            raise ValueError(f"no protobuf wire type {kind}")
        yield key >> 3, value


def occurrence(data):
    """An `Occurrence`: (line, start column, end column, symbol, roles), the end
    `None` on another line; `None` without a range."""
    place, symbol, roles = [], "", 0
    for number, value in fields(data):
        if number == 1:
            at = 0
            while at < len(value):
                part, at = varint(value, at)
                place.append(part)
        elif number == 2:
            symbol = value.decode()
        elif number == 3:
            roles = value
        # `single_line_range` and `multi_line_range`, which leave out a zero.
        elif number in (8, 9):
            parts = dict(fields(value))
            place = [parts.get(n, 0) for n in ((1, 2, 3) if number == 8 else (1, 2, 3, 4))]
    if len(place) == 3:
        return place[0], place[1], place[2], symbol, roles
    if len(place) == 4:
        return place[0], place[1], None, symbol, roles
    return None


def read_scip(path):
    """Each document's occurrences, by its path in the project."""
    documents = {}
    with open(path, "rb") as file:
        index = file.read()
    for number, document in fields(index):
        if number != 2:
            continue
        name, found = None, []
        for part, value in fields(document):
            if part == 1:
                name = value.decode()
            elif part == 2:
                found.append(occurrence(value))
        # A local symbol is one document's.
        documents[name] = [
            (line, start, end, f"{name} {symbol}" if symbol.startswith("local ") else symbol, roles)
            for line, start, end, symbol, roles in filter(None, found)
        ]
    return documents


def is_function(symbol):
    """Whether a symbol is a function's or a method's: `f().`, an overload's
    `f(+1).`, a C++ function's `f(49f6e7a06ebc5aa8).`."""
    return re.search(r"\([^()]*\)\.$", symbol) is not None


def is_cpp(path):
    return re.search(r"\.(c|cc|cpp|cxx|h|hh|hpp|hxx|cu|cuh)$", path) is not None


def is_declared(path, before):
    """Whether what `before` leads to on a line of `path` is a function's name
    in its declaration, which scip-clang gives as a reference to it: `int` in
    `int total(int id);`."""
    if not is_cpp(path):
        return False
    word = re.search(r"(\w+|[>*&])\s*[*&]*\s*$", before)
    return bool(word) and before[-1:] in " *&" and word[1] not in (
        "return", "co_return", "co_await", "else", "do", "throw", "case", "new", "delete", "&",
        "*", "and", "or", "not",
    )


def is_made_by_macro(path, name, symbol):
    """Whether `name`, on a line of `path`, is a C macro's that makes the
    function `symbol`: the source calls no function there, `TEST_ENTRY(open)`."""
    return (
        is_cpp(path)
        and re.fullmatch(r"[A-Z][A-Z0-9_]+", name) is not None
        and re.search(rf"\b{name}\([^()]*\)\.$", symbol) is None
    )


class Project:
    """What the SCIP index says of the project's files."""

    def __init__(self, root, documents):
        self.root = os.path.realpath(root)
        self.documents = documents
        self.sources = {}
        # Where each symbol is defined, and what is written on each line.
        self.defined = collections.defaultdict(set)
        self.named = collections.defaultdict(list)
        # The calls of the project's functions, (file, line, name), each with
        # the symbols it may be of.
        self.calls = collections.defaultdict(set)
        for path, occurrences in documents.items():
            for line, _, _, symbol, roles in occurrences:
                if roles & DEFINES:
                    self.defined[symbol].add((path, line + 1))
        meant = self.brought_in(documents)
        for path, occurrences in documents.items():
            lines = self.lines(path)
            for line, start, end, symbol, roles in occurrences:
                if roles & DEFINES or end is None or line >= len(lines):
                    continue
                name = lines[line][start:end]
                symbol = meant.get(symbol, symbol)
                # The object that Scala's compiler makes for a case class.
                if symbol.endswith(".") and symbol not in self.defined:
                    of_class = symbol[:-1] + "#"
                    symbol = of_class if of_class in self.defined else symbol
                # The constructor, right after the name of what Scala's `new` makes.
                if not name:
                    made = re.search(r"\bnew\s+(?:\w+\.)*(\w+)(?:\[.*\])?$", lines[line][:start])
                    if made and is_function(symbol) and symbol in self.defined:
                        self.calls[path, line + 1, made[1]].add(symbol)
                    continue
                # A template of which only specialisations have a body is
                # defined where it is declared: `struct Function;`.
                if is_cpp(path) and re.search(
                    rf"\b(class|struct|union)\s+{re.escape(name)}\s*;", lines[line]
                ):
                    self.defined[symbol].add((path, line + 1))
                self.named[path, line + 1].append((name, symbol))
                # The parenthesis, after type arguments if any.
                called = re.match(r"\s*(::)?(<[^()]*>)?\s*\(", lines[line][end:])
                if called and is_declared(path, lines[line][:start]):
                    continue
                if is_made_by_macro(path, name, symbol):
                    continue
                if called and is_function(symbol) and symbol in self.defined:
                    self.calls[path, line + 1, name].add(symbol)

    def brought_in(self, documents):
        """What each name that a C++ `using shop::Cart;` brings in stands for:
        scip-clang has such a line define a symbol of its own, which the code
        below it refers to."""
        meant = {}
        for path, occurrences in documents.items():
            if not is_cpp(path):
                continue
            lines = self.lines(path)
            of_line = collections.defaultdict(lambda: (set(), set()))
            for line, start, end, symbol, roles in occurrences:
                if end is None or line >= len(lines):
                    continue
                brings = re.match(r"\s*using\s+(?:typename\s+)?[\w:]*::(\w+)\s*;", lines[line])
                if brings and brings[1] == lines[line][start:end]:
                    of_line[line][not roles & DEFINES].add(symbol)
            for new, old in of_line.values():
                if len(old) == 1:
                    meant.update(dict.fromkeys(new - old, *old))
        return meant

    def lines(self, path):
        if path not in self.sources:
            try:
                with open(os.path.join(self.root, path), encoding="utf-8", errors="replace") as file:
                    self.sources[path] = file.read().split("\n")
            except OSError:
                self.sources[path] = []
        return self.sources[path]

    def defines(self, symbol, path, first, last):
        """Whether `symbol` is defined by what spans the lines `first` to `last`
        of `path`, or in the lines above that lead to it with no statement
        between: `const total: Totals<` … `> = (items) => {`."""
        for file, line in self.defined.get(symbol, ()):
            if file == path and line <= last:
                above = "".join(self.lines(path)[line - 1 : first - 1])
                if line >= first or (first - line <= 8 and not re.search(r"[;{}]", above)):
                    return True
        return False

    def makes(self, symbol, name, path, first):
        """Whether what starts on the line `first` of `path` and is called `name`
        is the constructor of the type `symbol`, which some indexers name where
        code makes one (`new Cart()`)."""
        return bool(re.search(rf"[/#]{re.escape(name)}#$", symbol)) and any(
            file == path and line <= first for file, line in self.defined.get(symbol, ())
        )

    def overloads(self, symbol):
        """The symbols `symbol` may stand for: scip-dotnet names the first of a
        C# extension's overloads for each of them."""
        yield symbol
        if symbol.startswith("scip-dotnet ") and symbol.endswith("()."):
            for number in range(1, 40):
                overload = f"{symbol[:-2]}+{number})."
                if overload in self.defined:
                    yield overload

    def is_of(self, symbol, name, path, first, last):
        """Whether a call of `name` that refers to `symbol` is of what spans the
        lines `first` to `last` of `path`."""
        return self.makes(symbol, name, path, first) or any(
            self.defines(overload, path, first, last) for overload in self.overloads(symbol)
        )

    def is_type_of(self, symbol, name, kind, path, first, last):
        """Whether `symbol`, a type's or a module's, is what spans the lines
        `first` to `last` of `path` and is called `name`."""
        if kind == "module" and re.search(rf"[` ./]{re.escape(name)}`?/(__init__:)?$", symbol):
            return True
        return self.is_of(symbol, name, path, first, last) or any(
            file == path and first <= line <= min(last, first + 3)
            for file, line in self.defined.get(symbol, ())
        )

    def signature_end(self, path, first, last):
        """The last line of the signature of what spans the lines `first` to
        `last`: the one its body, or what it is given, starts on."""
        lines = self.lines(path)
        for line in range(first, min(last, first + SIGNATURE_LINES)):
            if re.search(r"[{;]|:\s*$|=>|\)\s*$|=\s*$", lines[line - 1]):
                return line
        return min(last, first + SIGNATURE_LINES)

    def unknown(self, symbol):
        """Whether the indexer names `symbol` without having found it."""
        return " local " in symbol and symbol not in self.defined

    def at(self, path, line, name):
        """The symbols `name` refers to on `line`, else on the line of the
        chained call that starts there; and that line."""
        here = [symbol for written, symbol in self.named[path, line] if written == name]
        if here:
            return here, line
        lines = self.lines(path)
        member = re.compile(r"(\.|::|->)\s*" + re.escape(name) + r"\b")
        for below in range(line, min(line + CHAIN_LINES, len(lines))):
            if member.search(lines[below]):
                line = below + 1
                break
        return [symbol for written, symbol in self.named[path, line] if written == name], line


def edges(database, root):
    """The index's calls: (file, lines, name, target file, its first and last
    line, whether ambiguous)."""
    connection = sqlite3.connect(f"file:{database}?mode=ro", uri=True)
    rows = connection.execute(
        "SELECT s.file_path, t.name, t.file_path, t.start_line, t.end_line, r.metadata"
        " FROM relationships r JOIN entities s ON s.id = r.source_id"
        " JOIN entities t ON t.id = r.target_id WHERE r.relationship_type = 'calls'"
    )
    for source, name, target, first, last, metadata in rows:
        metadata = json.loads(metadata or "{}")
        is_ambiguous = metadata.get("ambiguous") is True
        for lines, ambiguous in (("lines", is_ambiguous), ("ambiguous_lines", True)):
            yield (
                os.path.relpath(source, root),
                metadata.get(lines, []),
                metadata.get("called_name", name),
                os.path.relpath(target, root),
                first,
                last,
                ambiguous,
            )


def functions(database, root):
    """The functions of the index, by file: (name, first line, last line)."""
    found = collections.defaultdict(list)
    connection = sqlite3.connect(f"file:{database}?mode=ro", uri=True)
    for path, name, first, last in connection.execute(
        "SELECT file_path, name, start_line, end_line FROM entities"
        " WHERE type = 'function'"
    ):
        found[os.path.relpath(path, root)].append((name, first, last))
    return found


def measure_types(project, database):
    """The shares of links to types: see the module's text."""
    connection = sqlite3.connect(f"file:{database}?mode=ro", uri=True)
    named = collections.defaultdict(list)
    for (path, line), names in project.named.items():
        named[path].append((line, names))
    for lines in named.values():
        lines.sort()

    right = wrong = undecided = 0
    linked = set()
    for source, path, first, last, name, target, start, end, kind, metadata in connection.execute(
        "SELECT s.id, s.file_path, s.start_line, s.end_line, t.name, t.file_path, t.start_line,"
        " t.end_line, t.type, r.metadata FROM relationships r"
        " JOIN entities s ON s.id = r.source_id JOIN entities t ON t.id = r.target_id"
        " WHERE r.relationship_type IN ('uses', 'inherits', 'implements')"
    ):
        path, target = (os.path.relpath(file, project.root) for file in (path, target))
        if path not in project.documents:
            continue
        symbols = [
            symbol
            for line, names in named[path]
            if first <= line <= last
            for written, symbol in names
            if written.split(".")[-1] == name
        ]
        if any(project.is_type_of(symbol, name, kind, target, start, end) for symbol in symbols):
            linked.add((source, target, start))
            right += json.loads(metadata or "{}").get("ambiguous") is not True
        elif all(project.unknown(symbol) for symbol in symbols):
            undecided += 1
        elif json.loads(metadata or "{}").get("ambiguous") is not True:
            wrong += 1

    entities = collections.defaultdict(list)
    for entity, path, first, last in connection.execute(
        "SELECT id, file_path, start_line, end_line FROM entities"
        " WHERE type NOT IN ('module', 'namespace', 'constant')"
    ):
        entities[os.path.relpath(path, project.root)].append((first, last, entity))
    wanted = found = 0
    for path, lines in named.items():
        for first, last, entity in entities.get(path, ()):
            until = project.signature_end(path, first, last)
            within = [
                (start, end) for start, end, _ in entities[path] if first < start and end <= last
            ]
            for line, names in lines:
                if not first <= line <= until or any(a <= line <= b for a, b in within):
                    continue
                for written, symbol in names:
                    places = project.defined.get(symbol, ())
                    # A macro's name refers to the types it expands to as well.
                    called = re.search(r"([^/#.`$ ]+)`?#$", symbol)
                    if not places or not called or called[1] != written.split(".")[-1]:
                        continue
                    if any(file == path and first <= at <= last for file, at in places):
                        continue
                    wanted += 1
                    # A definition starts above its name where attributes or
                    # modifiers lead to it, and below it in a `type (` group.
                    found += any(
                        (entity, file, start) in linked
                        for file, at in places
                        for start in range(at - SIGNATURE_LINES, at + 4)
                    )
    return {
        "type_precision": share(right, right + wrong),
        "type_recall": share(found, wanted),
        "types_right": right,
        "types_wrong": wrong,
        "types_undecided": undecided,
        "types_in_signatures": wanted,
    }


def share(part, whole):
    return round(part / whole, 3) if whole else None


def measure(project, database):
    right = collections.Counter()
    wrong = collections.Counter()
    undecided = 0
    found = set()
    names = collections.Counter()
    defined = functions(database, project.root)
    calls = {
        (path, line, name)
        for (path, line, name), symbols in project.calls.items()
        if not any(
            called == name
            and first <= line <= last
            and any(project.defines(symbol, path, first, last) for symbol in symbols)
            for called, first, last in defined[path]
        )
    }
    for source, lines, name, target, first, last, ambiguous in edges(database, project.root):
        if source not in project.documents:
            continue
        for line in lines:
            symbols, line = project.at(source, line, name)
            if any(project.is_of(symbol, name, target, first, last) for symbol in symbols):
                right[ambiguous] += 1
                found.add((source, line, name))
                # Ruby's `Cart.new` is a call of `Cart`, which defines the
                # `initialize` that scip-ruby has it refer to.
                found.update(
                    (source, line, written)
                    for written, symbol in project.named[source, line]
                    if written == "new" and project.defines(symbol, target, first, last)
                )
            elif all(project.unknown(symbol) for symbol in symbols):
                undecided += 1
            else:
                wrong[ambiguous] += 1
                if not ambiguous:
                    names[name] += 1

    return {
        "certain_precision": share(right[False], right[False] + wrong[False]),
        "ambiguous_precision": share(right[True], right[True] + wrong[True]),
        "recall": share(len(found & calls), len(calls)),
        "certain_right": right[False],
        "certain_wrong": wrong[False],
        "ambiguous_right": right[True],
        "ambiguous_wrong": wrong[True],
        "undecided": undecided,
        "calls": len(calls),
        "wrong_names": dict(names.most_common(12)),
        **measure_types(project, database),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("project", help="the directory both indexes are of")
    parser.add_argument("scip", help="its SCIP index, with paths relative to it")
    parser.add_argument("database", help="its Devscriptor index")
    parser.add_argument("--min", action="append", default=[], metavar="KEY=VALUE")
    arguments = parser.parse_args()

    documents = read_scip(arguments.scip)
    result = measure(Project(arguments.project, documents), arguments.database)
    print(json.dumps(result, indent=2))
    below = []
    for minimum in arguments.min:
        key, _, value = minimum.partition("=")
        if result[key] is None or result[key] < float(value):
            below.append(f"{key} is {result[key]}, below {value}")
    if below:
        sys.exit("\n".join(below))


if __name__ == "__main__":
    main()
