#!/usr/bin/env python3
"""Write the licenses of everything a devscriptor executable is built from.

    third-party-licenses.py TARGET OUTPUT
    third-party-licenses.py x86_64-unknown-linux-gnu dist/THIRD-PARTY-LICENSES.txt

An archive of Devscriptor holds the file beside the executable: the licenses of
the libraries compiled into it ask that their text goes with every copy. It names
each library built for TARGET, with its version, license and source, then gives
each license text once, with the libraries it is the text of. The texts are the
files in the libraries' own packages, those of code they vendor included, and the
ones that come with the code vendored under crates/, which VENDORED names.

A library that says it is under the MIT license and carries no text of it gets
the license's standard text with its authors' names. One that carries no text and
does not offer MIT fails the script: add its text to its package's entry in TEXTS.
"""

import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
LICENSE_FILE = re.compile(r"(licen[cs]e|copying|unlicense|notice|copyright)", re.IGNORECASE)
# Not in the executable: a package's development tools, tests and examples.
SKIPPED = {"node_modules", "tests", "examples", "benches", "wasm-stdlib", "target"}
# The code of others under crates/: its name, license and source, and the file that
# holds its license text, whole or as its first comment.
VENDORED = [
    (
        "sqlite-sync",
        "Apache-2.0",
        "https://github.com/sqliteai/sqlite-sync",
        "crates/sqlite-sync/vendor/sqlite-sync/LICENSE",
    ),
    (
        "fractional-indexing",
        "MIT",
        "https://github.com/sqliteai/fractional-indexing",
        "crates/sqlite-sync/vendor/fractional-indexing/LICENSE",
    ),
    (
        "LZ4 (in sqlite-sync)",
        "BSD-2-Clause",
        "https://github.com/lz4/lz4",
        "crates/sqlite-sync/vendor/sqlite-sync/src/lz4.c",
    ),
    (
        "khash (in sqlite-sync)",
        "MIT",
        "https://github.com/attractivechaos/klib",
        "crates/sqlite-sync/vendor/sqlite-sync/src/khash.h",
    ),
    (
        "tree-sitter-vb-dotnet",
        "MIT",
        "https://github.com/CodeAnt-AI/tree-sitter-vb-dotnet",
        "crates/vb-grammar/LICENSE-tree-sitter-vb-dotnet",
    ),
]
# The license text of a package that carries none and does not offer MIT, by name.
TEXTS = {}

MIT = """MIT License

Copyright (c) {authors}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def cargo(*args):
    return subprocess.run(
        ["cargo", *args, "--locked"], cwd=ROOT, check=True, capture_output=True, encoding="utf-8"
    ).stdout


def packages(target):
    """The packages the executable is built from."""
    tree = cargo(
        "tree", "-p", "devscriptor-cli", "-e", "normal", "--target", target, "--prefix", "none", "-f", "{p}"
    )
    built = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    found = json.loads(cargo("metadata", "--format-version", "1"))["packages"]
    return sorted(
        (p for p in found if (p["name"], "v" + p["version"]) in built),
        key=lambda p: (p["name"], p["version"]),
    )


def license_files(folder):
    for path, folders, files in os.walk(folder):
        folders[:] = sorted(f for f in folders if f not in SKIPPED)
        for name in sorted(files):
            if LICENSE_FILE.match(name) and not name.endswith((".rs", ".py", ".html")):
                yield pathlib.Path(path, name)


def clean(text):
    return "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").strip("\n").split("\n"))


def read(path):
    return clean(path.read_text(encoding="utf-8", errors="replace"))


def vendored():
    """What VENDORED names, each with its text; fails on code it leaves out."""
    left = {f for crate in ROOT.glob("crates/*") for f in license_files(crate)}
    for name, terms, source, text in VENDORED:
        path = ROOT / text
        left.discard(path)
        text = read(path)
        if path.suffix in (".c", ".h"):
            comment = re.search(r"/\*(.*?)\*/", text, re.DOTALL)
            text = clean(comment[1]) if comment else ""
        if "copyright" not in text.lower():
            sys.exit(f"No license text in {path}")
        yield name, terms, source, text
    if left:
        sys.exit("Not in VENDORED: " + ", ".join(sorted(str(f.relative_to(ROOT)) for f in left)))


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    target, output = sys.argv[1], pathlib.Path(sys.argv[2])
    listed, texts, without = [], {}, []

    for name, terms, source, text in vendored():
        listed.append(f"{name}  |  {terms}  |  {source}")
        texts.setdefault(text, []).append(name)

    for package in packages(target):
        if package["source"] is None:
            continue
        folder = pathlib.Path(package["manifest_path"]).parent
        label = f"{package['name']} {package['version']}"
        files = [f for f in license_files(folder) if read(f)]
        for file in files:
            # Below the package's own folder, the text is that of code it vendors.
            inside = file.parent.relative_to(folder).as_posix()
            texts.setdefault(read(file), []).append(label if inside == "." else f"{label} ({inside})")
        terms = package["license"] or "see its text below"
        source = package["repository"] or f"https://crates.io/crates/{package['name']}"
        listed.append(f"{label}  |  {terms}  |  {source}")
        if files:
            continue
        if package["name"] in TEXTS:
            text = TEXTS[package["name"]]
        elif re.search(r"\bMIT\b", terms):
            names = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in package["authors"])
            text = MIT.format(authors=names or f"the {package['name']} authors")
        else:
            without.append(f"{label} ({terms})")
            continue
        texts.setdefault(text, []).append(label)

    if without:
        sys.exit("No license text for: " + ", ".join(without))

    rule = "=" * 80
    parts = [
        "Devscriptor is free software under the GNU General Public License, version 3\n"
        "(LICENSE). Its executable also contains the libraries below, each under its own\n"
        "license. Their license texts follow the list.\n",
        "\n".join(sorted(listed, key=str.lower)) + "\n",
    ]
    for text, used_by in sorted(texts.items(), key=lambda t: sorted(t[1])[0].lower()):
        names = ", ".join(sorted(dict.fromkeys(used_by), key=str.lower))
        parts.append(f"{rule}\n{names}\n{rule}\n\n{text}\n")
    output.write_text("\n".join(parts), encoding="utf-8", newline="\n")
    print(f"{output}: {len(listed)} libraries, {len(texts)} license texts")


if __name__ == "__main__":
    main()
