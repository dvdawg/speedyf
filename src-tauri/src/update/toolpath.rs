//! Where the build tools are. An app opened from Finder gets launchd's bare
//! PATH, without Homebrew, conda or `~/.cargo/bin`; a person's terminal gets
//! the PATH their shell's setup files build, and that is where they installed
//! pnpm, node and cargo. So ask their shell, the way their terminal starts
//! it: a login shell alone is not enough where the tools are set up in
//! `~/.zshrc` (conda, for one), so interactive too.
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Brackets the PATH in the shell's output, so whatever its setup files
/// print around it (a greeting, a conda notice) is left out.
const MARK: &str = "__SPEEDYF_PATH__";

/// How long one shell gets to start and answer.
const LIMIT: Duration = Duration::from_secs(20);

/// The PATH every step of an update runs with: the user's interactive login
/// shell's, else their login shell's, else this app's own; with
/// `~/.cargo/bin` added when it exists, as the README asks of everyone.
pub fn tool_path() -> String {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let shell = Path::new(&shell);
    let path = shell_path(shell, &["-l", "-i"], LIMIT)
        .or_else(|| shell_path(shell, &["-l"], LIMIT))
        .or_else(|| std::env::var("PATH").ok())
        .unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".into());
    match std::env::var_os("HOME") {
        Some(home) => with_cargo_bin(&path, Path::new(&home)),
        None => path,
    }
}

/// The text between the first two markers, when there is any.
pub(crate) fn parse_marked(output: &str) -> Option<String> {
    let start = output.find(MARK)? + MARK.len();
    let len = output[start..].find(MARK)?;
    let path = &output[start..start + len];
    (!path.is_empty()).then(|| path.to_string())
}

/// `path` with `<home>/.cargo/bin` on the end, when that folder exists and
/// is not on it already.
pub(crate) fn with_cargo_bin(path: &str, home: &Path) -> String {
    let bin = home.join(".cargo").join("bin");
    let bin_text = bin.display().to_string();
    if !bin.is_dir() || path.split(':').any(|p| p == bin_text) {
        return path.to_string();
    }
    if path.is_empty() {
        bin_text
    } else {
        format!("{path}:{bin_text}")
    }
}

/// The PATH `shell flags... -c` reports, or None if it fails, prints no
/// marked PATH, or takes longer than `limit` (a setup file waiting for an
/// answer nobody can give: stdin is empty).
pub(crate) fn shell_path(shell: &Path, flags: &[&str], limit: Duration) -> Option<String> {
    let script = format!("printf '%s%s%s' '{MARK}' \"$PATH\" '{MARK}'");
    let mut child = Command::new(shell)
        .args(flags)
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Read on a thread so a chatty shell never blocks on a full pipe while
    // this one waits for it to exit.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
        text
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    parse_marked(&reader.join().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::time::{Duration, Instant};

    #[test]
    fn parse_marked_ignores_what_setup_files_print() {
        let out = "Welcome!\n__SPEEDYF_PATH__/a:/b__SPEEDYF_PATH__\nbye";
        assert_eq!(parse_marked(out).as_deref(), Some("/a:/b"));
        assert_eq!(parse_marked("no markers here"), None);
        assert_eq!(parse_marked("__SPEEDYF_PATH____SPEEDYF_PATH__"), None);
    }

    // A colon-separated PATH is the Unix shape; a Windows drive letter
    // ("C:") splits it, and its separator is not '/'.
    #[cfg(unix)]
    #[test]
    fn with_cargo_bin_appends_once() {
        let home = tempfile::tempdir().unwrap();
        // No ~/.cargo/bin: nothing to add.
        assert_eq!(with_cargo_bin("/usr/bin", home.path()), "/usr/bin");
        let bin = home.path().join(".cargo/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let added = format!("/usr/bin:{}", bin.display());
        assert_eq!(with_cargo_bin("/usr/bin", home.path()), added);
        assert_eq!(with_cargo_bin(&added, home.path()), added);
    }

    #[cfg(unix)]
    #[test]
    fn shell_path_gives_up_on_a_hanging_shell() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("slow-shell");
        std::fs::write(&shell, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = Instant::now();
        assert_eq!(shell_path(&shell, &[], Duration::from_secs(1)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn shell_path_reads_a_real_shell() {
        let path = shell_path(
            std::path::Path::new("/bin/sh"),
            &[],
            Duration::from_secs(10),
        )
        .expect("a PATH");
        assert!(path.contains("/bin"), "{path}");
    }
}
