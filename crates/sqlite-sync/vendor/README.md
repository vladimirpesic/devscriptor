# Vendored sources

| Directory | Project | Version | License |
| --- | --- | --- | --- |
| `sqlite-sync/` | [sqliteai/sqlite-sync](https://github.com/sqliteai/sqlite-sync) | 1.2.4, commit `bb42b713c78a38239b24e7ba249ad609e55cf17a` | Apache-2.0 |
| `fractional-indexing/` | [sqliteai/fractional-indexing](https://github.com/sqliteai/fractional-indexing) | commit `ddaf4147101462b7062c549f3fad82fe9775e645` | MIT |

The files are the projects' own, unchanged. Of sqlite-sync these are `src/` and
`src/sqlite/` without what only its network layer, its PostgreSQL extension and its
command line use. They are written for GCC and Clang; what MSVC lacks for them is in
`../build.rs` and `../msvc/`. To take another version, replace the files, name the
version here and in `src/lib.rs`, and run `cargo test -p devscriptor-sqlite-sync` and
`cargo test -p devscriptor-core --test test_shared_notes`.
