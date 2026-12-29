//! Build sqlite-sync from `vendor/`, against the SQLite rusqlite bundles.

use std::path::PathBuf;

/// The files of `vendor/`, without sqlite-sync's network layer.
const SOURCES: &[&str] = &[
    "sqlite-sync/src/block.c",
    "sqlite-sync/src/cloudsync.c",
    "sqlite-sync/src/dbutils.c",
    "sqlite-sync/src/lz4.c",
    "sqlite-sync/src/pk.c",
    "sqlite-sync/src/utils.c",
    "sqlite-sync/src/sqlite/cloudsync_changes_sqlite.c",
    "sqlite-sync/src/sqlite/cloudsync_sqlite.c",
    "sqlite-sync/src/sqlite/database_sqlite.c",
    "sqlite-sync/src/sqlite/sql_sqlite.c",
    "fractional-indexing/fractional_indexing.c",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=msvc");
    println!("cargo:rerun-if-changed=vendor");
    let vendor = PathBuf::from("vendor");
    let sqlite = std::env::var_os("DEP_SQLITE3_INCLUDE")
        .expect("libsqlite3-sys says where the headers of the SQLite it builds are");
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let environment = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let mut build = cc::Build::new();
    build
        .files(SOURCES.iter().map(|file| vendor.join(file)))
        .include(vendor.join("sqlite-sync/src"))
        .include(vendor.join("sqlite-sync/src/sqlite"))
        .include(vendor.join("fractional-indexing"))
        .include(sqlite)
        // Part of the program, not a library SQLite loads.
        .define("SQLITE_CORE", None)
        .define("CLOUDSYNC_OMIT_NETWORK", None)
        .define("CLOUDSYNC_OMIT_PRINT_RESULT", None)
        // sqlite-vec, in the same program, has a function of this name, too.
        .define("vtab_set_error", "cloudsync_vtab_set_error")
        .std("c11")
        .warnings(false);
    match system.as_str() {
        "windows" => {
            // The program does not export the extension's entry point, as a
            // library would; its header does not say so, and MSVC refuses to
            // compile two declarations that differ in it.
            build.define("dllexport", "");
            if environment == "msvc" {
                build
                    .include("msvc")
                    .define("strcasecmp", "_stricmp")
                    // fractional-indexing defines its own in GNU C, unless
                    // there is one; `__max` is the C library's.
                    .define("max", "__max");
            }
            // The randomness of its ids, and `htonl`.
            println!("cargo:rustc-link-lib=bcrypt");
            println!("cargo:rustc-link-lib=ws2_32");
        }
        "macos" => println!("cargo:rustc-link-lib=framework=Security"),
        // glibc has `getentropy` from 2.25 on, and the release builds run
        // from 2.17 on: `src/lib.rs` has it for them.
        _ => {
            build.define("getentropy", "devscriptor_getentropy");
            build.define("_GNU_SOURCE", None);
        }
    }
    build.compile("cloudsync");
}
