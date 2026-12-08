use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    record_source();
    tauri_build::build()
}

/// Tells the app where it was built from and at which commit, for Install
/// Update (src/update): the checkout to pull and rebuild, and whether the
/// running build is already its HEAD. Never fails the build: without git, or
/// outside a repository, the commit is simply unknown.
fn record_source() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let checkout = manifest.parent().unwrap_or(&manifest).to_path_buf();
    println!("cargo:rustc-env=SPEEDYF_SOURCE_DIR={}", checkout.display());
    let commit = git(&checkout, &["rev-parse", "HEAD"]).unwrap_or_default();
    println!("cargo:rustc-env=SPEEDYF_BUILD_COMMIT={commit}");

    // Record the commit again whenever HEAD moves: a checkout, a commit, a
    // pull. HEAD's reflog gains a line on every one of those, even when the
    // branch ref itself is packed and its loose file appears only later
    // (cargo would never have been told to watch it). Asking git for the
    // paths keeps this right in a worktree, where `.git` is a file pointing
    // elsewhere.
    let mut watched = vec![
        "HEAD".to_string(),
        "logs/HEAD".to_string(),
        "packed-refs".to_string(),
    ];
    if let Some(reference) = git(&checkout, &["symbolic-ref", "-q", "HEAD"]) {
        watched.push(reference);
    }
    for name in watched {
        if let Some(path) = git(&checkout, &["rev-parse", "--git-path", &name]) {
            let path = Path::new(&path);
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                checkout.join(path)
            };
            // A missing file would make cargo rerun this on every build
            // (packed-refs does not always exist).
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}

/// One git query's trimmed output, or None when git is missing or says no.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!text.is_empty()).then_some(text)
}
