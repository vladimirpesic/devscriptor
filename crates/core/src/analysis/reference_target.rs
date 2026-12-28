//! The definitions in other files that a file's references show it to depend
//! on, in the languages whose imports do not
//! ([`imports_show_dependencies`](super::import_target::imports_show_dependencies)).
//!
//! The scan resolves a name as well as the index allows, and one that nothing
//! else explains to the only definition of it in the project: a `collect()` at
//! the end of a chain to a function called `collect`, `env!` to one called
//! `env`. That serves a question about a function, where a possible caller is
//! worth seeing, but not one about a file, which such guesses tie to files it
//! has nothing to do with. Here a reference counts only when its file says
//! where the definition is.

use std::path::Path;
use std::sync::Arc;

use crate::database::{CrossFileReference, ReferencedDefinition};
use crate::parser::ImportInfo;
use crate::parser::symbol_table::{CallScope, ModuleFiles, same_type_name};

/// How far from its file a name can be defined when neither the name nor an
/// import of it says where.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// In the file, or a module it imports every name of.
    File,
    /// In its package too, the files of its folder.
    Folder,
    /// Anywhere: the language has one space of names, its imports bring in all
    /// that a file declares, or the index records none of them.
    Project,
}

impl Reach {
    fn of(language: &str) -> Self {
        match language {
            "rust" => Self::File,
            "go" | "java" | "kotlin" | "c_sharp" | "php" => Self::Folder,
            _ => Self::Project,
        }
    }
}

/// The roots of the paths that name the standard library of `language`, where no
/// project defines anything: `std::task` is no `task` folder of its own.
fn library_roots(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &["std", "core", "alloc"],
        "java" | "kotlin" => &["java", "javax", "kotlin"],
        "c_sharp" => &["System"],
        _ => &[],
    }
}

/// The first segment of a path: `std` of `std::task`, `java` of `java.util`.
fn root(path: &str) -> &str {
    path.split(['.', ':']).next().unwrap_or(path)
}

/// The definitions that `reference`, made in a file with `imports`, shows its
/// file to depend on. None when several fit it equally well, unless all of them
/// are in one file, as a function's overloads are.
pub fn definitions_shown<'a>(
    reference: &'a CrossFileReference,
    imports: &'a [ImportInfo],
) -> impl Iterator<Item = &'a ReferencedDefinition> {
    let definitions = &reference.definitions;
    let certain = reference.candidates < 2
        || (definitions.len() == reference.candidates
            && definitions
                .iter()
                .all(|definition| definition.file_path == definitions[0].file_path));
    definitions
        .iter()
        .map(Arc::as_ref)
        .filter(move |definition| {
            certain
                && reference
                    .qualifiers
                    .iter()
                    .any(|qualifier| is_shown(reference, qualifier.as_deref(), definition, imports))
        })
}

/// Whether the name of `reference`, qualified by `qualifier`, says that it is
/// `definition`:
///
/// - through a path, which names the definition's type or module
///   (`Order::new`, `money::round`), unless that is the standard library's
///   ([`library_roots`]): `std::time::Instant::now`, or `Instant::now` where
///   an import binds it to that;
/// - through a value, when an import binds it (`orders.Find` in Go), or it is
///   named after the type the definition is a member of (`cart.total`, for
///   `Cart`);
/// - by itself, when an import of the name is of the definition's module, or
///   the language lets a name reach that far without one ([`Reach`]). A member
///   of a type is never named by itself: it is called on an expression the
///   index does not keep, whose type is not known.
fn is_shown(
    reference: &CrossFileReference,
    qualifier: Option<&str>,
    definition: &ReferencedDefinition,
    imports: &[ImportInfo],
) -> bool {
    let importer = Path::new(&reference.file_path);
    let file = Path::new(&definition.file_path);
    let is_library = |path: &str| library_roots(&reference.language).contains(&root(path));
    let is_of_its_module = |import: &ImportInfo| {
        !is_library(&import.source_module)
            && ModuleFiles::of(&import.source_module, importer).hold(file)
    };
    let binds =
        |import: &ImportInfo, name: &str| import.bound_name(&reference.language) == Some(name);

    match CallScope::of(
        qualifier,
        reference.owner.as_deref(),
        &reference.name,
        &reference.language,
    ) {
        CallScope::Path(_) => {
            let path = qualifier.unwrap_or_default();
            return !is_library(path)
                && !imports
                    .iter()
                    .any(|import| binds(import, root(path)) && is_library(&import.source_module));
        }
        CallScope::Receiver { named, head, .. } | CallScope::Standard { named, head, .. } => {
            return imports.iter().any(|import| binds(import, head))
                || definition
                    .owner
                    .as_deref()
                    .is_some_and(|owner| same_type_name(owner, named));
        }
        CallScope::Any | CallScope::Free | CallScope::Own(_) | CallScope::Macro => {}
    }

    let mut of_the_name = imports
        .iter()
        .filter(|import| binds(import, &reference.name))
        .peekable();
    if of_the_name.peek().is_some() {
        return of_the_name.any(is_of_its_module);
    }
    if definition.owner.is_some() {
        return false;
    }
    match Reach::of(&reference.language) {
        Reach::File => imports
            .iter()
            .any(|import| import.is_wildcard && is_of_its_module(import)),
        Reach::Folder => file.parent() == importer.parent() || imports.iter().any(is_of_its_module),
        Reach::Project => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(module: &str, name: &str) -> ImportInfo {
        ImportInfo {
            local_name: name.to_string(),
            source_module: module.to_string(),
            original_name: None,
            is_wildcard: name == "*",
            line: 1,
        }
    }

    /// A reference to a definition: the file it is in, its language, its name
    /// and what qualifies it, the file's imports, the definition's file and
    /// the type it is a member of, and whether it shows a dependency.
    type Case<'a> = (
        &'a str,
        &'a str,
        &'a str,
        Option<&'a str>,
        &'a [(&'a str, &'a str)],
        &'a str,
        Option<&'a str>,
        bool,
    );

    #[track_caller]
    fn check(cases: &[Case]) {
        for (file, language, name, qualifier, imports, target, owner, shown) in cases {
            let imports: Vec<ImportInfo> = imports
                .iter()
                .map(|(module, name)| import(module, name))
                .collect();
            let reference = CrossFileReference {
                file_path: (*file).to_string(),
                language: (*language).to_string(),
                owner: Some("Own".to_string()),
                name: (*name).to_string(),
                qualifiers: vec![qualifier.map(str::to_string)],
                lines: vec![1],
                candidates: 1,
                definitions: vec![Arc::new(ReferencedDefinition {
                    file_path: (*target).to_string(),
                    name: (*name).to_string(),
                    entity_type: "function".to_string(),
                    owner: owner.map(str::to_string),
                })],
            };
            assert_eq!(
                definitions_shown(&reference, &imports).count() == 1,
                *shown,
                "{language}: {qualifier:?} {name} in {file} with {imports:?}, of {target}"
            );
        }
    }

    #[test]
    fn a_path_or_a_value_named_after_the_type_shows_where_a_member_is() {
        let (rs, cart) = ("/app/src/main.rs", "/app/src/cart.rs");
        check(&[
            (
                rs,
                "rust",
                "new",
                Some("Cart::"),
                &[],
                cart,
                Some("Cart"),
                true,
            ),
            (rs, "rust", "round", Some("cart::"), &[], cart, None, true),
            (
                rs,
                "rust",
                "total",
                Some("cart"),
                &[],
                cart,
                Some("Cart"),
                true,
            ),
            (
                rs,
                "rust",
                "total",
                Some("self.cart"),
                &[],
                cart,
                Some("Cart"),
                true,
            ),
            // The standard library's, by its path or by an import.
            (
                rs,
                "rust",
                "now",
                Some("std::time::Instant::"),
                &[],
                cart,
                Some("Instant"),
                false,
            ),
            (
                rs,
                "rust",
                "now",
                Some("Instant::"),
                &[("std::time", "Instant")],
                cart,
                Some("Instant"),
                false,
            ),
            (
                rs,
                "rust",
                "now",
                Some("Instant::"),
                &[("crate::time", "Instant")],
                cart,
                Some("Instant"),
                true,
            ),
            // Its own type's, in another file.
            (
                rs,
                "rust",
                "total",
                Some("self"),
                &[],
                cart,
                Some("Own"),
                true,
            ),
            // A value of a type its name does not tell.
            (
                rs,
                "rust",
                "total",
                Some("x"),
                &[],
                cart,
                Some("Cart"),
                false,
            ),
            (rs, "rust", "total", Some("x"), &[], cart, None, false),
        ]);
    }

    #[test]
    fn an_import_shows_where_the_name_it_binds_is() {
        let (rs, cart) = ("/app/src/main.rs", "/app/src/cart.rs");
        let (go, java) = ("/app/web/api.go", "/app/shop/web/Api.java");
        let of_cart: &[(&str, &str)] = &[("crate::cart", "total")];
        let of_other: &[(&str, &str)] = &[("rust_decimal::math", "total")];
        let task = "/app/src/task/local.rs";
        check(&[
            // The standard library's `task`, not the project's.
            (
                rs,
                "rust",
                "Context",
                None,
                &[("std::task", "Context")],
                task,
                None,
                false,
            ),
            (
                rs,
                "rust",
                "Context",
                None,
                &[("std::task", "*")],
                task,
                None,
                false,
            ),
            (
                rs,
                "rust",
                "Context",
                None,
                &[("crate::task", "Context")],
                task,
                None,
                true,
            ),
            (rs, "rust", "total", None, of_cart, cart, None, true),
            // Another module's, whatever this one defines.
            (rs, "rust", "total", None, of_other, cart, None, false),
            (
                rs,
                "rust",
                "total",
                None,
                &[("crate::cart", "*")],
                cart,
                None,
                true,
            ),
            (
                rs,
                "rust",
                "total",
                None,
                &[("crate::tax", "*")],
                cart,
                None,
                false,
            ),
            (
                go,
                "go",
                "Find",
                Some("orders"),
                &[("example.com/shop/orders", "orders")],
                "/app/orders/store.go",
                None,
                true,
            ),
            // A type a signature names, whose package the file imports.
            (
                go,
                "go",
                "Order",
                None,
                &[("example.com/shop/orders", "orders")],
                "/app/orders/store.go",
                None,
                true,
            ),
            (
                java,
                "java",
                "Order",
                None,
                &[("shop.orders", "*")],
                "/app/shop/orders/Order.java",
                None,
                true,
            ),
            // The library's `List`, not the one beside the file.
            (
                java,
                "java",
                "List",
                None,
                &[("java.util.List", "List")],
                "/app/shop/web/List.java",
                None,
                false,
            ),
        ]);
    }

    #[test]
    fn a_name_alone_reaches_as_far_as_its_language_lets_it() {
        check(&[
            (
                "/app/a.rs",
                "rust",
                "total",
                None,
                &[],
                "/app/b.rs",
                None,
                false,
            ),
            (
                "/app/a.go",
                "go",
                "total",
                None,
                &[],
                "/app/b.go",
                None,
                true,
            ),
            (
                "/app/a.go",
                "go",
                "total",
                None,
                &[],
                "/app/x/b.go",
                None,
                false,
            ),
            (
                "/app/A.java",
                "java",
                "B",
                None,
                &[],
                "/app/B.java",
                None,
                true,
            ),
            (
                "/app/A.java",
                "java",
                "B",
                None,
                &[],
                "/app/x/B.java",
                None,
                false,
            ),
            (
                "/app/a.c",
                "c",
                "total",
                None,
                &[],
                "/app/x/b.c",
                None,
                true,
            ),
            (
                "/app/a.rb",
                "ruby",
                "total",
                None,
                &[],
                "/app/x/b.rb",
                None,
                true,
            ),
            // A method on an expression of an unknown type.
            (
                "/app/a.go",
                "go",
                "total",
                None,
                &[],
                "/app/b.go",
                Some("B"),
                false,
            ),
            (
                "/app/a.rb",
                "ruby",
                "total",
                None,
                &[],
                "/app/x/b.rb",
                Some("B"),
                false,
            ),
        ]);
    }

    /// One of several definitions is no dependency, but for the overloads of
    /// one file; two references of one name on a line are each certain.
    #[test]
    fn an_ambiguous_name_shows_a_file_only_when_all_it_may_be_is_in_it() {
        let shown = |candidates: usize, files: &[&str]| {
            let reference = CrossFileReference {
                file_path: "/app/a.c".to_string(),
                language: "c".to_string(),
                name: "total".to_string(),
                qualifiers: vec![None],
                candidates,
                definitions: files
                    .iter()
                    .map(|file| {
                        Arc::new(ReferencedDefinition {
                            file_path: (*file).to_string(),
                            ..ReferencedDefinition::default()
                        })
                    })
                    .collect(),
                ..CrossFileReference::default()
            };
            definitions_shown(&reference, &[]).count()
        };
        assert_eq!(shown(1, &["/app/b.c"]), 1);
        assert_eq!(shown(2, &["/app/b.c", "/app/c.c"]), 0);
        assert_eq!(shown(2, &["/app/b.c", "/app/b.c"]), 2);
        // Four tie, and the reference is linked to three.
        assert_eq!(shown(4, &["/app/b.c", "/app/b.c", "/app/b.c"]), 0);
        assert_eq!(shown(1, &["/app/b.c", "/app/c.c"]), 2);
    }
}
