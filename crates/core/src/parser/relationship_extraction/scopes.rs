//! Which of a file's own definitions a name is of where it is written: the
//! one its language sees from there. What a function declares is that
//! function's alone, a type in a type is seen from there and through the
//! outer one's name.

use super::*;
use std::collections::HashMap;

/// What a definition is declared in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Within {
    /// The file, or the namespace or module of this path in it.
    File(String),
    /// The type whose part of the file is this scope, by its name, if it has
    /// one.
    Type(usize, Option<String>),
    /// The function or block this scope is, which nothing outside sees.
    Local(usize),
}

/// The scopes of a file by how they nest: for each, in the order they start,
/// its number and the place in this order of the one around it.
#[derive(Debug, Default)]
pub(super) struct Nest {
    sorted: Vec<(usize, usize, usize)>,
    around: Vec<Option<usize>>,
}

impl Nest {
    /// How the scopes that start and end at `extents` nest.
    pub(super) fn new(extents: impl Iterator<Item = (usize, usize)>) -> Self {
        let mut sorted: Vec<(usize, usize, usize)> = extents
            .enumerate()
            .map(|(scope, (start, end))| (start, end, scope))
            .collect();
        sorted.sort_by_key(|&(start, end, scope)| (start, std::cmp::Reverse(end), scope));
        let mut open: Vec<usize> = Vec::new();
        let around = sorted
            .iter()
            .enumerate()
            .map(|(at, (_, end, _))| {
                while open.last().is_some_and(|&last| sorted[last].1 < *end) {
                    open.pop();
                }
                let around = open.last().copied();
                open.push(at);
                around
            })
            .collect();
        Self { sorted, around }
    }

    /// The scopes that hold the bytes from `start` to `end`, the innermost
    /// first; when `within`, without one that starts there.
    pub(super) fn holding(
        &self,
        start: usize,
        end: usize,
        within: bool,
    ) -> impl Iterator<Item = usize> {
        let first = self
            .sorted
            .partition_point(|&(from, _, _)| from < start || (!within && from == start))
            .checked_sub(1);
        std::iter::successors(first, |&at| self.around[at])
            .map(|at| self.sorted[at])
            .filter(move |&(_, to, _)| end <= to && (within || start < to))
            .map(|(_, _, scope)| scope)
    }
}

/// What a file defines, by where each is seen from.
pub(super) struct Definitions<'a> {
    /// The types of each name with what each is declared in, earliest first.
    types: HashMap<&'a str, Vec<(&'a Entity, Within)>>,
    /// The functions, constants and types of each name of which a function
    /// has one of its own.
    values: HashMap<&'a str, Vec<(&'a Entity, Within)>>,
}

impl<'a> Definitions<'a> {
    /// Those of the file whose entities are `by_name`, earliest first.
    pub(super) fn of(by_name: &HashMap<&'a str, Vec<&'a Entity>>, bindings: &Bindings<'_>) -> Self {
        let mut types = HashMap::new();
        let mut values = HashMap::new();
        for (&name, entities) in by_name {
            let of = |fits: &dyn Fn(&Entity) -> bool| -> Vec<(&'a Entity, Within)> {
                entities
                    .iter()
                    .filter(|entity| fits(entity))
                    .map(|entity| (*entity, bindings.within(entity)))
                    .collect()
            };
            let of_types = of(&Entity::is_type_definition);
            if !of_types.is_empty() {
                types.insert(name, of_types);
            }
            let of_values = of(&|entity| {
                matches!(entity, Entity::Function(_) | Entity::Constant(_))
                    || entity.is_type_definition()
            });
            if of_values
                .iter()
                .any(|(_, within)| matches!(within, Within::Local(_)))
            {
                values.insert(name, of_values);
            }
        }
        Self { types, values }
    }

    /// The definitions that `name`, used as a value or called at the byte
    /// `at`, may be of: a function's own where it is in it, else the file's.
    /// `None` when no function has one of its own, or a type around does.
    pub(super) fn seen_value(
        &self,
        name: &str,
        at: usize,
        bindings: &Bindings<'_>,
    ) -> Option<Vec<&'a Entity>> {
        let values = self.values.get(name)?;
        for scope in bindings.around(at) {
            let seen: Vec<&Entity> = values
                .iter()
                .filter(|(_, within)| *within == scope)
                .map(|(entity, _)| *entity)
                .collect();
            if seen.is_empty() {
                continue;
            }
            return (!matches!(scope, Within::Type(..))).then_some(seen);
        }
        Some(Vec::new())
    }

    /// The types that `name`, written at the byte `at` after `path` in the
    /// code of the type `owner`, is of; none when the file does not tell.
    pub(super) fn seen(
        &self,
        name: &str,
        path: Option<&str>,
        at: usize,
        owner: Option<&str>,
        bindings: &Bindings<'_>,
    ) -> Vec<&'a Entity> {
        let Some(types) = self.types.get(name) else {
            return Vec::new();
        };
        let those = |fits: &dyn Fn(&Within) -> bool| -> Vec<&'a Entity> {
            types
                .iter()
                .filter(|(_, within)| fits(within))
                .map(|(entity, _)| *entity)
                .collect()
        };
        let in_type =
            |name: &str| those(&|within| matches!(within, Within::Type(_, Some(of)) if of == name));
        let language = bindings.language;
        let around = || bindings.around(at);
        match path.map(last_segment) {
            // Rust's `Self::Error`, PHP's `static`.
            Some("Self" | "self" | "static") => {
                for scope in around() {
                    if let Within::Type(..) = scope {
                        let own = those(&|within| *within == scope);
                        if !own.is_empty() {
                            return own;
                        }
                    }
                }
                owner.map(in_type).unwrap_or_default()
            }
            Some("super" | "crate") => Vec::new(),
            // `Cart.Item`, of a `Cart` in this file; C++'s `detail::Item`.
            Some(last) => {
                let nested = in_type(last);
                if !nested.is_empty() || !matches!(language, "cpp" | "cuda" | "rust") {
                    return nested;
                }
                those(&|within| {
                    matches!(within, Within::File(path)
                        if path.rsplit("::").next() == Some(last))
                })
            }
            None => {
                for scope in around() {
                    let seen = match &scope {
                        // Those of a Rust type are named through it, those of
                        // a Python class are its functions' only through it.
                        Within::Type(..) if language == "rust" => continue,
                        Within::Type(_, name) => {
                            let own = those(&|within| *within == scope);
                            match name {
                                // C#'s other part of the type, Swift's
                                // extension of it.
                                Some(name) if own.is_empty() => in_type(name),
                                _ => own,
                            }
                        }
                        Within::Local(_) | Within::File(_) => those(&|within| *within == scope),
                    };
                    if !seen.is_empty() {
                        return seen;
                    }
                }
                // C++'s `void Cart::add(Item item)`.
                match owner {
                    Some(owner) if matches!(language, "cpp" | "cuda") => in_type(owner),
                    _ => Vec::new(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scopes nest by the bytes they span, in whatever order they are found.
    #[test]
    fn the_scopes_around_a_place_are_told_innermost_first() {
        // 0: the file, 1: its last part, 2: its first, 3: in that one.
        let nest = Nest::new([(0, 100), (60, 90), (10, 50), (20, 30)].into_iter());
        let around = |start, end, within| nest.holding(start, end, within).collect::<Vec<_>>();
        assert_eq!(around(25, 25, false), [3, 2, 0]);
        assert_eq!(around(40, 40, false), [2, 0]);
        assert_eq!(around(55, 55, false), [0]);
        assert_eq!(around(65, 65, false), [1, 0]);
        // What a definition is in is not the scope it opens itself.
        assert_eq!(around(20, 30, true), [2, 0]);
        assert_eq!(around(20, 30, false), [3, 2, 0]);
        assert!(around(100, 100, false).is_empty());
    }
}
