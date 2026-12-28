//! The file an import names, when its place follows from the importing file's:
//! a relative import, as `../db.js`, `..core.db` and `"inc/util.h"`, and a
//! Python module of the project, as `app.core.db`.
//!
//! An import that names a package or a module path in another language
//! (`react`, `com.acme.Order`, `crate::db`) says nothing of where its file is
//! without the build's settings, and has no target here.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::parser::ImportInfo;
use crate::utils::slashed;

/// How the imports of a language name files.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Naming {
    /// Dots for the folders to go up, then module names: `.models`,
    /// `..core.db`; with no dots, from a folder modules are found in.
    Python,
    /// A path that starts with `.`, its extension or `index` file left off.
    JavaScript,
    /// JavaScript's, where `./db.js` can also be the TypeScript it is built from.
    TypeScript,
    /// `require_relative`'s path, its extension left off.
    Ruby,
    /// The file's path, but for a `package:` or `dart:` library.
    Dart,
    /// The file's path when it starts with `.`, else a package's.
    Solidity,
    /// The file's path: a quoted `#include`, a PHP `require`.
    Path,
}

impl Naming {
    /// How the file called `name` names others; `None` in a language whose
    /// imports name none by their place.
    fn of(name: &str) -> Option<Self> {
        let (_, extension) = name.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "py" | "pyi" | "pyw" => Self::Python,
            "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte" => Self::TypeScript,
            "rb" | "rake" | "gemspec" => Self::Ruby,
            "dart" => Self::Dart,
            "sol" => Self::Solidity,
            "c" | "h" | "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "ipp"
            | "tpp" | "inl" | "cppm" | "ixx" | "m" | "mm" | "cu" | "cuh" | "php" => Self::Path,
            _ => return None,
        })
    }
}

/// The extensions a script's import may leave off. Each language looks for its
/// own first.
const TYPESCRIPT_EXTENSIONS: [&str; 5] = ["ts", "tsx", "d.ts", "mts", "cts"];
const JAVASCRIPT_EXTENSIONS: [&str; 6] = ["js", "jsx", "mjs", "cjs", "vue", "svelte"];

/// The TypeScript files each built extension can stand for.
const BUILT_FROM: [(&str, &[&str]); 4] = [
    ("js", &["ts", "tsx", "d.ts"]),
    ("jsx", &["tsx"]),
    ("mjs", &["mts"]),
    ("cjs", &["cts"]),
];

/// Resolves imports to indexed files.
pub struct ImportTargets<'a> {
    /// Each file as it is stored, by its path with `/` between folders.
    files: HashMap<String, &'a str>,
}

impl<'a> ImportTargets<'a> {
    /// Over the indexed files, by their stored paths.
    pub fn new(files: impl IntoIterator<Item = &'a String>) -> Self {
        Self {
            files: files
                .into_iter()
                .map(|file| (slashed(file).into_owned(), file.as_str()))
                .collect(),
        }
    }

    /// The stored path of the file that `import`, in the file at `importer`,
    /// names by its place. `None` when it names none, or one not indexed.
    ///
    /// `line` is the source line the import is on: it tells
    /// `require_relative "x"` from `require "x"`, and `#include "x"` from
    /// `#include <x>`, which name different files.
    pub fn resolve(&self, importer: &str, import: &ImportInfo, line: &str) -> Option<&'a str> {
        let importer = slashed(importer);
        let (folder, name) = importer.rsplit_once('/')?;
        let naming = Naming::of(name)?;
        let module = slashed(&import.source_module);
        let dotted =
            matches!(&*module, "." | "..") || module.starts_with("./") || module.starts_with("../");
        match naming {
            Naming::Python => self.python(folder, &module, import),
            Naming::JavaScript | Naming::TypeScript => dotted
                .then(|| join(folder, &module))
                .flatten()
                .and_then(|place| self.script(&place, naming == Naming::TypeScript)),
            Naming::Ruby => {
                if !dotted && !line.contains("require_relative") {
                    return None;
                }
                let place = join(folder, &module)?;
                self.file(&place)
                    .or_else(|| self.file(&format!("{place}.rb")))
            }
            Naming::Solidity if !dotted => None,
            Naming::Dart if module.contains(':') => None,
            Naming::Path if line.contains('<') && !line.contains('"') => None,
            Naming::Solidity | Naming::Dart | Naming::Path => self.file(&join(folder, &module)?),
        }
    }

    /// The stored path of the file at `place`.
    fn file(&self, place: &str) -> Option<&'a str> {
        self.files.get(place).copied()
    }

    /// `from ..core import db`: one dot is the importing file's folder, each
    /// further one its parent. With no dots, `app.core` is looked for as Python
    /// is set up to find a project's modules: from each folder above the
    /// importing file that is no package itself, nearest first, and from the
    /// `src` folder in it.
    fn python(&self, folder: &str, module: &str, import: &ImportInfo) -> Option<&'a str> {
        let path = module.trim_start_matches('.');
        let dots = module.len() - path.len();
        let path = path.replace('.', "/");
        if dots > 0 {
            let package = join(folder, &"../".repeat(dots - 1))?;
            return self.python_module(&package, &path, import);
        }
        std::iter::successors(Some(folder), |folder| {
            folder.rsplit_once('/').map(|(parent, _)| parent)
        })
        .filter(|folder| self.python_package(folder).is_none())
        .find_map(|root| {
            self.python_module(root, &path, import)
                .or_else(|| self.python_module(&format!("{root}/src"), &path, import))
        })
    }

    /// What `import` takes from the module at `path` in `folder`, or from
    /// `folder`'s own package when `path` is empty: the module of that name in
    /// it if there is one, else something it defines.
    fn python_module(&self, folder: &str, path: &str, import: &ImportInfo) -> Option<&'a str> {
        let place = join(folder, path)?;
        let module_at = |place: &str| {
            self.python_package(place)
                .or_else(|| self.file(&format!("{place}.py")))
                .or_else(|| self.file(&format!("{place}.pyi")))
        };
        import
            .original_name
            .as_ref()
            .and_then(|name| module_at(&format!("{place}/{name}")))
            .or_else(|| {
                // Dots alone name a package, never the module beside it that
                // has its name.
                if path.is_empty() {
                    self.python_package(&place)
                } else {
                    module_at(&place)
                }
            })
    }

    /// The file that makes `folder` a package.
    fn python_package(&self, folder: &str) -> Option<&'a str> {
        self.file(&format!("{folder}/__init__.py"))
            .or_else(|| self.file(&format!("{folder}/__init__.pyi")))
    }

    /// The JavaScript or TypeScript file at `place`: itself, the source of the
    /// built file it names, with the extension left off, or a folder's `index`.
    fn script(&self, place: &str, typescript: bool) -> Option<&'a str> {
        let source = || {
            let (stem, extension) = place.rsplit_once('.')?;
            let (_, sources) = BUILT_FROM.iter().find(|(built, _)| *built == extension)?;
            self.with_extension(stem, sources.iter())
        };
        let left_off = |place: &str| {
            let (own, other): (&[&str], &[&str]) = if typescript {
                (&TYPESCRIPT_EXTENSIONS, &JAVASCRIPT_EXTENSIONS)
            } else {
                (&JAVASCRIPT_EXTENSIONS, &TYPESCRIPT_EXTENSIONS)
            };
            self.with_extension(place, own.iter().chain(other))
        };
        let exact = || self.file(place);
        let named = if typescript {
            source().or_else(exact)
        } else {
            exact().or_else(source)
        };
        named
            .or_else(|| left_off(place))
            .or_else(|| left_off(&format!("{place}/index")))
    }

    /// The first of `extensions` that `place` exists with.
    fn with_extension<'e>(
        &self,
        place: &str,
        mut extensions: impl Iterator<Item = &'e &'e str>,
    ) -> Option<&'a str> {
        extensions.find_map(|extension| self.file(&format!("{place}.{extension}")))
    }
}

/// `path` from `folder`, both with `/`, its `.` and `..` followed. `None` for
/// an absolute path, or one that leaves the root.
fn join(folder: &str, path: &str) -> Option<String> {
    if path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                // The first part is the root: empty, or a Windows drive.
                if parts.len() < 2 {
                    return None;
                }
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether the imports of the file at `path` show which files it depends on:
/// Python's and JavaScript's, which use nothing of another file without one,
/// and name it so that it can be found.
pub fn imports_show_dependencies(path: &str) -> bool {
    is_script(path) || Naming::of(path) == Some(Naming::Python)
}

/// Whether the file at `path` is JavaScript or TypeScript.
pub fn is_script(path: &str) -> bool {
    matches!(
        Naming::of(path),
        Some(Naming::JavaScript | Naming::TypeScript)
    )
}

/// What a JavaScript or TypeScript file takes from others without an import of
/// its own names: `export … from "./x"`, and TypeScript's
/// `import x = require("./x")`. The index records neither, as neither binds a
/// name its references resolve through.
pub fn unbound_script_imports(file: &str, content: &str) -> Vec<ImportInfo> {
    static FROM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"(?m)^[ \t]*(?:"#,
            r#"export\s+(?:type\s+)?(?:\*(?:\s*as\s+[\w$]+)?|\{[^}]*\})\s*from\s*"#,
            r#"|(?:export\s+)?import\s+(?:type\s+)?[\w$]+\s*=\s*require\s*\(\s*"#,
            r#")["']([^"'\n]+)["']"#
        ))
        .expect("valid pattern")
    });
    if !is_script(file) {
        return Vec::new();
    }
    FROM.captures_iter(content)
        .filter_map(|found| {
            let module = found.get(1)?;
            let before = &content[..found.get(0)?.start()];
            // Not in a block comment.
            if before.rfind("/*") > before.rfind("*/") {
                return None;
            }
            let line = content[..module.start()].matches('\n').count() + 1;
            Some(ImportInfo {
                local_name: "*".to_string(),
                source_module: module.as_str().to_string(),
                original_name: None,
                is_wildcard: true,
                line: u32::try_from(line).unwrap_or(u32::MAX),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(module: &str, name: Option<&str>) -> ImportInfo {
        ImportInfo {
            local_name: name.unwrap_or("*").to_string(),
            source_module: module.to_string(),
            original_name: name.map(str::to_string),
            is_wildcard: name.is_none(),
            line: 1,
        }
    }

    /// An import and what it resolves to: the importer, the module, the name
    /// taken from it, the source line, and the target.
    type Case<'a> = (&'a str, &'a str, Option<&'a str>, &'a str, Option<&'a str>);

    /// Checks `cases` among `files`, with Unix paths and with Windows ones.
    fn check(files: &[&str], cases: &[Case]) {
        let unix = |path: &str| format!("/work/{path}");
        let windows = |path: &str| format!(r"C:\work\{}", path.replace('/', r"\"));
        for stored in [&unix as &dyn Fn(&str) -> String, &windows] {
            let files: Vec<String> = files.iter().map(|file| stored(file)).collect();
            let targets = ImportTargets::new(&files);
            for (importer, module, name, line, target) in cases {
                assert_eq!(
                    targets.resolve(&stored(importer), &import(module, *name), line),
                    target.map(stored).as_deref(),
                    "{module} ({name:?}) in {}",
                    stored(importer)
                );
            }
        }
    }

    #[test]
    fn a_python_import_goes_up_a_package_for_each_dot() {
        check(
            &[
                "app/__init__.py",
                "app/config.py",
                "app/orders/__init__.py",
                "app/orders/models.py",
                "app/orders/api.py",
                "app/core/__init__.py",
                "app/core/db.py",
                "app/orders.py",
                "app/plain/util.py",
                "app/stubs.pyi",
            ],
            &[
                // A module of the package, or what the package itself defines.
                (
                    "app/orders/api.py",
                    ".",
                    Some("models"),
                    "",
                    Some("app/orders/models.py"),
                ),
                (
                    "app/orders/api.py",
                    ".",
                    Some("VERSION"),
                    "",
                    Some("app/orders/__init__.py"),
                ),
                (
                    "app/orders/api.py",
                    ".models",
                    Some("Order"),
                    "",
                    Some("app/orders/models.py"),
                ),
                (
                    "app/orders/api.py",
                    ".models",
                    None,
                    "",
                    Some("app/orders/models.py"),
                ),
                (
                    "app/orders/api.py",
                    "..",
                    Some("config"),
                    "",
                    Some("app/config.py"),
                ),
                (
                    "app/orders/api.py",
                    "..core",
                    Some("db"),
                    "",
                    Some("app/core/db.py"),
                ),
                (
                    "app/orders/api.py",
                    "..core.db",
                    Some("connect"),
                    "",
                    Some("app/core/db.py"),
                ),
                (
                    "app/orders/api.py",
                    "..stubs",
                    Some("T"),
                    "",
                    Some("app/stubs.pyi"),
                ),
                // A package is imported before a module of its name.
                (
                    "app/config.py",
                    ".orders",
                    Some("x"),
                    "",
                    Some("app/orders/__init__.py"),
                ),
                // A folder with no `__init__.py` has nothing of its own.
                ("app/plain/util.py", ".", Some("x"), "", None),
                ("app/config.py", ".plain", Some("x"), "", None),
                (
                    "app/config.py",
                    ".plain",
                    Some("util"),
                    "",
                    Some("app/plain/util.py"),
                ),
                // Not indexed, or above the root.
                ("app/config.py", ".missing", Some("x"), "", None),
                ("app/config.py", ".......x", Some("y"), "", None),
            ],
        );
    }

    /// An absolute import of the project's own code starts from a folder that
    /// is no package: beside the package, a script's own, or `src`.
    #[test]
    fn an_absolute_python_import_finds_the_projects_own_modules() {
        check(
            &[
                "src/app/__init__.py",
                "src/app/core/__init__.py",
                "src/app/core/db.py",
                "src/app/json.py",
                "tests/test_db.py",
                "tests/helpers.py",
                "tools/run.py",
                "tools/os.py",
            ],
            &[
                (
                    "src/app/json.py",
                    "app.core.db",
                    Some("connect"),
                    "",
                    Some("src/app/core/db.py"),
                ),
                (
                    "src/app/json.py",
                    "app.core",
                    Some("db"),
                    "",
                    Some("src/app/core/db.py"),
                ),
                (
                    "src/app/json.py",
                    "app",
                    Some("VERSION"),
                    "",
                    Some("src/app/__init__.py"),
                ),
                (
                    "tests/test_db.py",
                    "app.core.db",
                    None,
                    "",
                    Some("src/app/core/db.py"),
                ),
                (
                    "tests/test_db.py",
                    "helpers",
                    Some("fixture"),
                    "",
                    Some("tests/helpers.py"),
                ),
                // The standard library's: a module inside a package is
                // imported by the package's name.
                ("src/app/core/db.py", "json", None, "", None),
                ("src/app/core/db.py", "os", None, "", None),
                ("tests/test_db.py", "app.missing", Some("x"), "", None),
            ],
        );
    }

    #[test]
    fn a_script_import_takes_what_its_path_leaves_off() {
        check(
            &[
                "web/index.ts",
                "web/main.ts",
                "web/old.js",
                "web/lib/util.ts",
                "web/lib/view.tsx",
                "web/lib/index.js",
                "web/lib/data.service.ts",
                "web/both.js",
                "web/both.ts",
                "web/Cart.vue",
            ],
            &[
                (
                    "web/main.ts",
                    "./lib/util",
                    Some("u"),
                    "",
                    Some("web/lib/util.ts"),
                ),
                (
                    "web/main.ts",
                    "./lib/util.js",
                    Some("u"),
                    "",
                    Some("web/lib/util.ts"),
                ),
                (
                    "web/main.ts",
                    "./lib/view.js",
                    Some("v"),
                    "",
                    Some("web/lib/view.tsx"),
                ),
                (
                    "web/main.ts",
                    "./lib/data.service",
                    Some("d"),
                    "",
                    Some("web/lib/data.service.ts"),
                ),
                (
                    "web/main.ts",
                    "./Cart.vue",
                    Some("Cart"),
                    "",
                    Some("web/Cart.vue"),
                ),
                (
                    "web/main.ts",
                    "./lib",
                    Some("l"),
                    "",
                    Some("web/lib/index.js"),
                ),
                (
                    "web/main.ts",
                    "./lib/",
                    Some("l"),
                    "",
                    Some("web/lib/index.js"),
                ),
                ("web/lib/util.ts", "..", Some("m"), "", Some("web/index.ts")),
                (
                    "web/lib/util.ts",
                    "../main",
                    Some("m"),
                    "",
                    Some("web/main.ts"),
                ),
                (
                    "web/lib/util.ts",
                    "./../lib/./view",
                    Some("v"),
                    "",
                    Some("web/lib/view.tsx"),
                ),
                // Each language looks for its own first.
                ("web/main.ts", "./both", Some("b"), "", Some("web/both.ts")),
                ("web/old.js", "./both", Some("b"), "", Some("web/both.js")),
                (
                    "web/old.js",
                    "./both.js",
                    Some("b"),
                    "",
                    Some("web/both.js"),
                ),
                // A package, whatever file has its name.
                ("web/main.ts", "old", Some("o"), "", None),
                ("web/main.ts", "../../../../x", Some("x"), "", None),
            ],
        );
    }

    #[test]
    fn a_path_is_followed_as_its_language_follows_it() {
        check(
            &[
                "c/main.c",
                "c/util.h",
                "c/inc/util.h",
                "c/stdio.h",
                "rb/app.rb",
                "rb/json.rb",
                "rb/lib/order.rb",
                "php/index.php",
                "php/lib/db.php",
                "dart/main.dart",
                "dart/cart.dart",
                "sol/A.sol",
                "sol/lib/B.sol",
                "rust/lib.rs",
                "rust/db.rs",
            ],
            &[
                (
                    "c/main.c",
                    "util.h",
                    None,
                    r#"#include "util.h""#,
                    Some("c/util.h"),
                ),
                (
                    "c/inc/util.h",
                    "../util.h",
                    None,
                    r#"#include "../util.h""#,
                    Some("c/util.h"),
                ),
                ("c/main.c", "stdio.h", None, "#include <stdio.h>", None),
                (
                    "rb/app.rb",
                    "lib/order",
                    None,
                    "require_relative 'lib/order'",
                    Some("rb/lib/order.rb"),
                ),
                (
                    "rb/lib/order.rb",
                    "../app",
                    None,
                    "require_relative '../app'",
                    Some("rb/app.rb"),
                ),
                ("rb/app.rb", "json", None, "require 'json'", None),
                (
                    "php/index.php",
                    "./lib/db.php",
                    None,
                    "require './lib/db.php';",
                    Some("php/lib/db.php"),
                ),
                (
                    "dart/main.dart",
                    "cart.dart",
                    None,
                    "import 'cart.dart';",
                    Some("dart/cart.dart"),
                ),
                ("dart/main.dart", "package:x/cart.dart", None, "", None),
                ("sol/lib/B.sol", "../A.sol", None, "", Some("sol/A.sol")),
                ("sol/A.sol", "lib/B.sol", None, "", None),
                ("rust/lib.rs", "db", None, "use db;", None),
            ],
        );
    }

    #[test]
    fn a_script_reexports_what_it_does_not_import() {
        let content = "export * from './star';\nexport * as ns from \"./ns\";\n\
                       export {\n  a,\n  b as c,\n} from '../named';\n\
                       export type { T } from './types';\nimport old = require('./old');\n\
                       // export * from './comment';\n/*\nexport * from './block';\n*/\n\
                       export { local };\nexport const from = './constant';\n";
        let found: Vec<(String, u32)> = unbound_script_imports("index.ts", content)
            .into_iter()
            .map(|import| (import.source_module, import.line))
            .collect();
        let expected = [
            ("./star", 1),
            ("./ns", 2),
            ("../named", 6),
            ("./types", 7),
            ("./old", 8),
        ];
        assert_eq!(
            found,
            expected.map(|(module, line)| (module.to_string(), line))
        );
        assert!(unbound_script_imports("index.py", content).is_empty());
    }
}
