//! Whether rust-analyzer can read the Rust standard library's sources.
//!
//! rust-analyzer type-checks against the standard library's source code, which
//! a toolchain holds only with its `rust-src` component. Without it the
//! analysis loads no `core` or `std`: valid code is reported wrong — `!` on a
//! `bool` (E0600), an array where a slice is taken (E0308), an index into a
//! `Vec` (E0608). `cargo check` is unaffected: it compiles with `rust-std`.
//! While the sources are missing, a diagnostics answer leaves rust-analyzer's
//! own findings out, but for syntax errors, and says why.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The variable rust-analyzer reads the standard library's sources from,
/// before it looks in the sysroot.
const SRC_PATH_VAR: &str = "RUST_SRC_PATH";

/// Where in a sysroot the `rust-src` component keeps the library's sources.
const LIBRARY_IN_SYSROOT: &str = "lib/rustlib/src/rust/library";

/// The longest `rustc --print sysroot` may take.
const ASK_RUSTC: Duration = Duration::from_secs(10);

/// The sysroot of the toolchain the project in `folder` builds with, when it
/// holds no standard library sources and `RUST_SRC_PATH` names none; `None`
/// when rust-analyzer can read them, or when the toolchain cannot be asked.
///
/// The toolchain is asked as rust-analyzer asks it: `rustc --print sysroot` in
/// the project, under the server's environment `env` (`RUSTC` naming the
/// compiler, when set), so that a `rust-toolchain.toml` picks it. A toolchain
/// the project names but rustup has not installed is not installed for it.
pub(super) async fn missing_std_sources(
    folder: &Path,
    env: &HashMap<String, String>,
) -> Option<PathBuf> {
    let var = |name: &str| {
        env.get(name)
            .map(std::ffi::OsString::from)
            .or_else(|| std::env::var_os(name))
    };
    if var(SRC_PATH_VAR).is_some_and(|dir| Path::new(&dir).is_dir()) {
        return None;
    }
    let rustc = var("RUSTC").unwrap_or_else(|| "rustc".into());
    let asked = tokio::process::Command::new(rustc)
        .args(["--print", "sysroot"])
        .current_dir(folder)
        .envs(env)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(ASK_RUSTC, asked).await.ok()?.ok()?;
    if !output.status.success() {
        return None;
    }
    let sysroot = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    (sysroot.is_dir() && !sysroot.join(LIBRARY_IN_SYSROOT).is_dir()).then_some(sysroot)
}

/// Whether `diagnostic` holds without the standard library's sources: one
/// rust-analyzer did not make — `cargo check`'s or clippy's — or a syntax
/// error, which reads no other code.
pub(super) fn holds_without_std_sources(diagnostic: &lsp_types::Diagnostic) -> bool {
    diagnostic.source.as_deref() != Some("rust-analyzer")
        || matches!(
            &diagnostic.code,
            Some(lsp_types::NumberOrString::String(code)) if code == "syntax-error"
        )
}

/// What a diagnostics answer says of the findings it leaves out while the
/// toolchain at `sysroot` has no standard library sources.
pub(super) fn notice(sysroot: &Path) -> String {
    format!(
        "rust-analyzer cannot read the Rust standard library's sources: the toolchain at {} \
         has no rust-src (`rustup component add rust-src` adds it). Its own type checks \
         are left out, as they report valid code wrong without them; syntax errors and \
         `cargo check`'s errors, which a save of the file starts, are kept.",
        sysroot.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnostic(source: Option<&str>, code: Option<&str>) -> lsp_types::Diagnostic {
        lsp_types::Diagnostic {
            source: source.map(ToString::to_string),
            code: code.map(|code| lsp_types::NumberOrString::String(code.to_string())),
            message: "message".to_string(),
            ..lsp_types::Diagnostic::default()
        }
    }

    /// rust-analyzer's type checks go; a syntax error and `cargo check`'s or
    /// clippy's findings stay.
    #[test]
    fn only_rust_analyzers_type_checks_need_the_sources() {
        assert!(!holds_without_std_sources(&diagnostic(
            Some("rust-analyzer"),
            Some("E0600")
        )));
        assert!(!holds_without_std_sources(&diagnostic(
            Some("rust-analyzer"),
            Some("unresolved-method")
        )));
        assert!(holds_without_std_sources(&diagnostic(
            Some("rust-analyzer"),
            Some("syntax-error")
        )));
        assert!(holds_without_std_sources(&diagnostic(
            Some("rustc"),
            Some("E0308")
        )));
        assert!(holds_without_std_sources(&diagnostic(Some("clippy"), None)));
    }

    /// A fake compiler that names a sysroot: the sources are missing until
    /// the sysroot holds them, or until `RUST_SRC_PATH` names a directory.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_sources_are_looked_for_where_rust_analyzer_looks() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let sysroot = dir.path().join("toolchain");
        std::fs::create_dir_all(&sysroot).unwrap();
        let rustc = dir.path().join("rustc");
        std::fs::write(&rustc, format!("#!/bin/sh\necho '{}'\n", sysroot.display())).unwrap();
        std::fs::set_permissions(&rustc, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut env = HashMap::from([("RUSTC".to_string(), rustc.display().to_string())]);
        // The test's own environment is not the server's.
        env.insert(SRC_PATH_VAR.to_string(), String::new());

        assert_eq!(
            missing_std_sources(dir.path(), &env).await,
            Some(sysroot.clone())
        );

        let sources = dir.path().join("src");
        std::fs::create_dir_all(&sources).unwrap();
        env.insert(SRC_PATH_VAR.to_string(), sources.display().to_string());
        assert_eq!(missing_std_sources(dir.path(), &env).await, None);

        env.insert(SRC_PATH_VAR.to_string(), String::new());
        std::fs::create_dir_all(sysroot.join(LIBRARY_IN_SYSROOT)).unwrap();
        assert_eq!(missing_std_sources(dir.path(), &env).await, None);
    }

    /// A compiler that cannot be run says nothing of the sources.
    #[tokio::test]
    async fn no_compiler_is_no_finding() {
        let dir = tempfile::tempdir().unwrap();
        let env = HashMap::from([(
            "RUSTC".to_string(),
            dir.path().join("missing-rustc").display().to_string(),
        )]);
        assert_eq!(missing_std_sources(dir.path(), &env).await, None);
    }
}
