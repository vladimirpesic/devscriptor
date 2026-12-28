//! The names an import of a project's own code may start or end with: those of
//! its folders and files, and of the packages its manifests declare.
//!
//! An import of any other name is of code outside the project (`use serde::…`,
//! `import express from "express"`), which none of the project's definitions
//! are.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::typing::place_name;

/// The file in which each language declares a package's name, by the
/// extensions of the files a package is of.
const MANIFESTS: &[(&[&str], &str)] = &[
    (&["rs"], "Cargo.toml"),
    (
        &[
            "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue", "svelte",
        ],
        "package.json",
    ),
    (&["dart"], "pubspec.yaml"),
    (&["go"], "go.mod"),
];

/// What a project's own code is found under.
#[derive(Debug, Default)]
pub(super) struct Places {
    /// Its folders, files and packages, by [`place_name`].
    names: HashSet<String>,
    /// The folder of each package it declares: a Go module's by its path, any
    /// other's by [`place_name`].
    packages: HashMap<String, PathBuf>,
}

impl Places {
    /// The places of the project at `root` with the files `paths`: the folders
    /// and files under it and `root` itself, and the packages declared in one
    /// of its folders or `root`.
    pub(super) fn of<'a>(root: &Path, paths: impl IntoIterator<Item = &'a str>) -> Self {
        let mut names = HashSet::new();
        let mut seen: HashSet<(&Path, &str)> = HashSet::new();
        let mut add = |name: Option<&std::ffi::OsStr>| {
            if let Some(name) = name.and_then(|name| name.to_str()) {
                names.insert(place_name(name));
            }
        };
        let mut manifests = Vec::new();
        add(root.file_name());
        for path in paths {
            let path = Path::new(path);
            add(path.file_stem());
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            let manifest = MANIFESTS
                .iter()
                .find(|(extensions, _)| extensions.contains(&extension))
                .map_or("", |(_, manifest)| manifest);
            for folder in path.ancestors().skip(1) {
                // The folders above one seen were seen with it.
                if !seen.insert((folder, manifest)) || !folder.starts_with(root) {
                    break;
                }
                if folder != root {
                    add(folder.file_stem());
                }
                if !manifest.is_empty() {
                    manifests.push((folder, manifest));
                }
            }
        }
        let mut packages = HashMap::new();
        for (folder, manifest) in manifests {
            let Ok(text) = std::fs::read_to_string(folder.join(manifest)) else {
                continue;
            };
            if let Some(name) = declared_name(&text) {
                let name = if manifest == "go.mod" {
                    name.to_string()
                } else {
                    place_name(name)
                };
                names.insert(name.clone());
                packages.insert(name, folder.to_path_buf());
            }
        }
        Self { names, packages }
    }

    /// Whether a folder, a file or a package is called `place`, a
    /// [`place_name`].
    pub(super) fn has(&self, place: &str) -> bool {
        self.names.contains(place)
    }

    /// The folder of the package that the module `module`, as code in
    /// `language` names it, is of or in, with what of the module is in it.
    pub(super) fn package_of<'m>(
        &self,
        module: &'m str,
        language: &str,
    ) -> Option<(&Path, &'m str)> {
        let split = |module: &'m str, at: &str| -> (&'m str, &'m str) {
            module.split_once(at).unwrap_or((module, ""))
        };
        let (name, rest) = match language {
            "rust" => split(module, "::"),
            "dart" => split(module.strip_prefix("package:")?, "/"),
            "go" => {
                return std::iter::successors(Some(module), |path| {
                    path.rsplit_once('/').map(|(above, _)| above)
                })
                .find_map(|path| {
                    let folder = self.packages.get(path)?;
                    Some((
                        folder.as_path(),
                        module[path.len()..].trim_start_matches('/'),
                    ))
                });
            }
            "javascript" | "typescript" | "tsx" | "vue" | "svelte" => {
                match module.strip_prefix('@') {
                    // `@acme/shop/cart`: the package `@acme/shop`.
                    Some(scoped) => {
                        let end = scoped
                            .match_indices('/')
                            .nth(1)
                            .map_or(scoped.len(), |(at, _)| at);
                        (&scoped[..end], scoped[end..].trim_start_matches('/'))
                    }
                    None => split(module, "/"),
                }
            }
            _ => return None,
        };
        let folder = self.packages.get(&place_name(name))?;
        Some((folder, rest))
    }
}

/// The package a manifest declares: `name = "shop"` of a `Cargo.toml`,
/// `"name": "@acme/shop"` of a `package.json`, `name: shop` of a
/// `pubspec.yaml`, `module github.com/acme/shop` of a `go.mod`.
fn declared_name(manifest: &str) -> Option<&str> {
    manifest.lines().find_map(|line| {
        let line = line.trim().trim_start_matches('{').trim_start();
        if let Some(module) = line.strip_prefix("module ") {
            return Some(module.trim());
        }
        let value = line
            .trim_start_matches('"')
            .strip_prefix("name")?
            .trim_start_matches('"')
            .trim_start()
            .strip_prefix(['=', ':'])?;
        let name = value
            .trim()
            .trim_end_matches(',')
            .trim_matches(['"', '\''])
            .trim_start_matches('@');
        (!name.is_empty()).then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projects_places_are_its_folders_files_and_packages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("checkout");
        std::fs::create_dir_all(root.join("crates/core/src")).unwrap();
        std::fs::write(
            root.join("crates/core/Cargo.toml"),
            "[package]\nname = \"shop-core\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        let file = root.join("crates/core/src/cart.rs");
        let places = Places::of(&root, [file.to_str().unwrap()]);
        for place in ["checkout", "crates", "core", "src", "cart", "shop_core"] {
            assert!(places.has(place), "{place} in {places:?}");
        }
        assert!(!places.has("serde"), "{places:?}");
        let above = place_name(dir.path().file_name().unwrap().to_str().unwrap());
        assert!(!places.has(&above), "{places:?}");
        let core = root.join("crates/core");
        assert_eq!(
            places.package_of("shop_core::cart", "rust"),
            Some((core.as_path(), "cart"))
        );
        assert_eq!(places.package_of("serde::de", "rust"), None);
    }

    #[test]
    fn an_import_names_a_package_as_its_language_does() {
        let places = Places {
            names: HashSet::new(),
            packages: [
                ("acme/shop", "/w/shop"),
                ("shop", "/w/dart"),
                ("example.com/shop", "/w/go"),
            ]
            .map(|(name, folder)| (name.to_string(), PathBuf::from(folder)))
            .into(),
        };
        for (module, language, folder, rest) in [
            ("@acme/shop/cart/line", "typescript", "/w/shop", "cart/line"),
            ("@acme/shop", "tsx", "/w/shop", ""),
            (
                "package:shop/src/cart.dart",
                "dart",
                "/w/dart",
                "src/cart.dart",
            ),
            ("example.com/shop/billing", "go", "/w/go", "billing"),
            ("example.com/shop", "go", "/w/go", ""),
        ] {
            assert_eq!(
                places.package_of(module, language),
                Some((Path::new(folder), rest)),
                "{module}"
            );
        }
        assert_eq!(places.package_of("example.com/shops", "go"), None);
    }

    #[test]
    fn a_manifest_declares_its_package() {
        for (manifest, name) in [
            ("[package]\nname = \"shop\"\n", "shop"),
            ("{\n  \"name\": \"@acme/shop\",\n", "acme/shop"),
            ("{\"name\": \"shop\"", "shop"),
            ("name: shop\ndescription: A shop\n", "shop"),
            (
                "module github.com/acme/shop\n\ngo 1.25\n",
                "github.com/acme/shop",
            ),
        ] {
            assert_eq!(declared_name(manifest), Some(name), "{manifest}");
        }
        assert_eq!(declared_name("[workspace]\nmembers = []\n"), None);
    }
}
