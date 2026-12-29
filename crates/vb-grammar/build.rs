//! Build the parser from `src/`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src");
    let environment = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let mut build = cc::Build::new();
    build
        .std("c11")
        .include("src")
        .files(["src/parser.c", "src/scanner.c"])
        .warnings(false);
    if environment == "msvc" {
        build.flag("-utf-8");
    }
    build.compile("tree-sitter-vb-dotnet");
}
