//! How far an update has got, finer than its steps: the build step split
//! into the interface (Vite), the Rust compile and the bundle by reading its
//! output, the crates cargo has compiled, and what each stage took, kept
//! for the next update's estimate.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The stages an update's time is counted in. `Check`, `Pull`, `Packages`
/// and `Copy` are steps of their own; the build step is the three between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Check,
    Pull,
    Packages,
    Interface,
    Rust,
    Bundle,
    Copy,
}

/// Seconds per stage.
pub type StageSecs = BTreeMap<Stage, u64>;

/// What the last finished update took, stage by stage, and how many crates
/// its Rust compile built: the next update's estimate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageRecord {
    pub stages: StageSecs,
    pub crates: Option<u32>,
}

/// Where the record is kept, beside `last-build-seconds`.
fn record_file(dir: &Path) -> PathBuf {
    dir.join("last-build-stages.json")
}

pub fn read_record(dir: &Path) -> Option<StageRecord> {
    let text = std::fs::read_to_string(record_file(dir)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_record(dir: &Path, record: &StageRecord) {
    if let Ok(text) = serde_json::to_string(record) {
        let _ = std::fs::write(record_file(dir), text);
    }
}

/// Follows the build step's output: Vite until cargo starts, then the
/// Rust compile, then Tauri's bundling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildWatch {
    pub stage: Stage,
    /// Crates cargo has said "Compiling" for.
    pub crates: u32,
    /// The one compiling now: "pdfium-render v0.8.27".
    pub current: Option<String>,
}

impl Default for BuildWatch {
    fn default() -> Self {
        BuildWatch {
            stage: Stage::Interface,
            crates: 0,
            current: None,
        }
    }
}

/// Lines cargo prints before its first "Compiling": the Rust compile has
/// begun once one of these shows.
const CARGO_START: [&str; 7] = [
    "Compiling ",
    "Updating ",
    "Locking ",
    "Downloading ",
    "Downloaded ",
    "Blocking ",
    "Fresh ",
];

impl BuildWatch {
    /// Reads one line of output. Answers whether anything shown changed.
    /// Stages only move forward.
    pub fn line(&mut self, raw: &str) -> bool {
        let clean = strip_ansi(raw);
        let line = clean.trim();
        if self.stage == Stage::Bundle {
            return false;
        }
        if line.starts_with("Bundling ")
            || line.starts_with("Built application")
            || (self.stage == Stage::Rust && line.starts_with("Finished "))
        {
            self.stage = Stage::Bundle;
            self.current = None;
            return true;
        }
        if let Some(rest) = line.strip_prefix("Compiling ") {
            self.stage = Stage::Rust;
            self.crates += 1;
            self.current = Some(crate_name(rest));
            return true;
        }
        let cargo_run = line.starts_with("Running ") && line.contains("cargo ");
        if self.stage == Stage::Interface
            && (cargo_run || CARGO_START.iter().any(|p| line.starts_with(p)))
        {
            self.stage = Stage::Rust;
            return true;
        }
        false
    }
}

/// "pdfium-render v0.8.27" from "pdfium-render v0.8.27", and "speedyf
/// v0.1.0" from "speedyf v0.1.0 (/path/to/src-tauri)".
fn crate_name(rest: &str) -> String {
    let rest = rest.trim();
    match rest.find(" (") {
        Some(at) => rest[..at].to_string(),
        None => rest.to_string(),
    }
}

/// Drops terminal colour codes (ESC [ ... letter), in case a tool colours
/// its output even into a pipe.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next() == Some('[') {
                for end in chars.by_ref() {
                    if end.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// One commit the update brings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
}

/// At most this many commits are listed; the panel says "and N more".
pub const COMMITS_KEPT: usize = 50;

/// `git log --format=%h%x09%s` output: a hash, a tab, a subject per line.
pub fn parse_commits(text: &str) -> Vec<Commit> {
    text.lines()
        .filter_map(|line| {
            let (hash, subject) = line.split_once('\t')?;
            let hash = hash.trim();
            (!hash.is_empty()).then(|| Commit {
                hash: hash.to_string(),
                subject: subject.trim().to_string(),
            })
        })
        .take(COMMITS_KEPT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(lines: &[&str]) -> BuildWatch {
        let mut w = BuildWatch::default();
        for line in lines {
            w.line(line);
        }
        w
    }

    #[test]
    fn vite_output_is_the_interface() {
        let w = watch(&[
            "        Info Running beforeBuildCommand `pnpm build`",
            "> speedyf@0.1.0 build /Users/me/speedyf",
            "> vite build",
            "vite v6.0.7 building for production...",
            "✓ 812 modules transformed.",
            "dist/index.html                  0.62 kB │ gzip:  0.38 kB",
            "✓ built in 6.12s",
        ]);
        assert_eq!(w, BuildWatch::default());
    }

    #[test]
    fn cargo_starting_moves_to_rust_and_counts_crates() {
        let mut w = watch(&["✓ built in 6.12s"]);
        assert!(!w.line("        Info Running beforeBuildCommand `pnpm build`"));
        assert!(w.line("     Running [tauri_cli] Command `cargo build --release`"));
        assert_eq!(w.stage, Stage::Rust);
        assert!(!w.line("    Updating crates.io index"));
        assert_eq!(w.crates, 0);
        assert!(w.line("   Compiling proc-macro2 v1.0.92"));
        assert!(w.line("   Compiling pdfium-render v0.8.27"));
        assert!(w.line("   Compiling speedyf v0.1.0 (/Users/me/speedyf/src-tauri)"));
        assert_eq!(w.crates, 3);
        assert_eq!(w.current.as_deref(), Some("speedyf v0.1.0"));
        assert!(!w.line("warning: unused variable: `x`"));
    }

    #[test]
    fn cargo_fetching_starts_rust() {
        let w = watch(&["✓ built in 6.12s", "    Updating crates.io index"]);
        assert_eq!(w.stage, Stage::Rust);
    }

    #[test]
    fn a_first_compiling_line_alone_starts_rust() {
        let w = watch(&["vite v6.0.7 building", "   Compiling serde v1.0.215"]);
        assert_eq!(w.stage, Stage::Rust);
        assert_eq!(w.crates, 1);
        assert_eq!(w.current.as_deref(), Some("serde v1.0.215"));
    }

    #[test]
    fn finishing_the_compile_or_bundling_is_the_bundle() {
        let w = watch(&[
            "   Compiling speedyf v0.1.0 (/x)",
            "    Finished `release` profile [optimized] target(s) in 9m 41s",
        ]);
        assert_eq!(w.stage, Stage::Bundle);
        assert_eq!(w.crates, 1);
        assert_eq!(w.current, None);
        let w = watch(&[
            "   Compiling speedyf v0.1.0 (/x)",
            "       Built application at: /x/target/release/speedyf",
        ]);
        assert_eq!(w.stage, Stage::Bundle);
        let w = watch(&["    Bundling SpeedyF.app (/x/bundle/macos/SpeedyF.app)"]);
        assert_eq!(w.stage, Stage::Bundle);
    }

    #[test]
    fn a_finished_line_from_vite_is_not_the_bundle() {
        let w = watch(&["Finished in 3s"]);
        assert_eq!(w.stage, Stage::Interface);
    }

    #[test]
    fn stages_never_go_back() {
        let mut w = watch(&["   Compiling a v1.0.0", "    Bundling SpeedyF.app (/x)"]);
        assert!(!w.line("   Compiling b v1.0.0"));
        assert_eq!(w.stage, Stage::Bundle);
        assert_eq!(w.crates, 1);
    }

    #[test]
    fn colour_codes_are_ignored() {
        let w = watch(&["\u{1b}[1m\u{1b}[32m   Compiling\u{1b}[0m libc v0.2.169"]);
        assert_eq!(w.stage, Stage::Rust);
        assert_eq!(w.current.as_deref(), Some("libc v0.2.169"));
    }

    #[test]
    fn commits_are_hash_and_subject() {
        let commits = parse_commits("1d08254\ttraffic lights level\n7a2afa1\tlive\tclock\n\n");
        assert_eq!(
            commits,
            vec![
                Commit {
                    hash: "1d08254".into(),
                    subject: "traffic lights level".into()
                },
                Commit {
                    hash: "7a2afa1".into(),
                    subject: "live\tclock".into()
                },
            ]
        );
        let many: String = (0..80).map(|i| format!("{i:07x}\tc{i}\n")).collect();
        assert_eq!(parse_commits(&many).len(), COMMITS_KEPT);
    }

    #[test]
    fn the_record_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_record(dir.path()), None);
        let record = StageRecord {
            stages: [(Stage::Rust, 540), (Stage::Bundle, 70)]
                .into_iter()
                .collect(),
            crates: Some(512),
        };
        write_record(dir.path(), &record);
        assert_eq!(read_record(dir.path()), Some(record));
        let text = std::fs::read_to_string(dir.path().join("last-build-stages.json")).unwrap();
        assert!(text.contains("\"rust\":540"), "{text}");
    }
}
