//! Sets the user's Buzz status (https://buzz.xyz) through the `buzz` command
//! that comes with Buzz desktop. That command signs requests with the
//! user's own identity once it is paired with Buzz desktop
//! (`buzz auth desktop pair`), so PlanMinder never holds a Nostr key.
//!
//! What the status says is decided in `engine.rs`; this module only runs the
//! command and explains a failure.

use crate::engine::BuzzStatus;
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A request that takes longer than this is given up and tried again later.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Where the command is usually found. An app opened from the Finder does
/// not get the shell's PATH, so these are looked at first.
fn candidates() -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::from("/Applications/Buzz.app/Contents/Resources/bin/buzz")];
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(PathBuf::from(&home).join("Applications/Buzz.app/Contents/Resources/bin/buzz"));
        paths.push(PathBuf::from(&home).join(".local/bin/buzz"));
    }
    paths.push(PathBuf::from("/opt/homebrew/bin/buzz"));
    paths.push(PathBuf::from("/usr/local/bin/buzz"));
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&path).map(|dir| dir.join("buzz")));
    }
    paths
}

/// The `buzz` command, if it is installed.
pub fn cli_path() -> Option<PathBuf> {
    candidates().into_iter().find(|path| path.is_file())
}

/// Text for one command-line argument: one line, no control characters.
fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// The arguments that set `status`, or clear the status for `None`.
pub fn status_args(status: Option<&BuzzStatus>) -> Vec<String> {
    let mut args: Vec<String> = vec!["users".into(), "set-status".into()];
    match status {
        Some(status) => {
            args.extend(["--text".into(), plain(&status.text)]);
            let emoji = plain(&status.emoji);
            if !emoji.is_empty() {
                args.extend(["--emoji".into(), emoji]);
            }
            // Buzz clears it at the block's end, even if PlanMinder is not running then.
            args.extend(["--expires".into(), status.until.to_string()]);
        }
        None => args.push("--clear".into()),
    }
    args
}

/// The command reports errors as JSON on its error output.
#[derive(Deserialize, Default)]
#[serde(default)]
struct CliError {
    message: String,
}

/// What a failed run means, in words the settings can show.
fn explain(code: Option<i32>, stderr: &[u8]) -> String {
    let said: String = serde_json::from_slice::<CliError>(stderr)
        .map(|e| e.message)
        .unwrap_or_else(|_| String::from_utf8_lossy(stderr).into_owned());
    let said: String = plain(&said).chars().take(200).collect();
    let detail = if said.is_empty() { String::new() } else { format!(" ({said})") };
    match code {
        Some(3) => format!(
            "Buzz did not accept the request{detail}. Pair the buzz command with Buzz desktop once: run `buzz auth desktop pair` in Terminal and approve it in Buzz."
        ),
        Some(2) => format!("Buzz could not be reached{detail}. Is Buzz desktop running and signed in?"),
        Some(code) => format!("The buzz command failed with code {code}{detail}."),
        None => "The buzz command was stopped.".to_string(),
    }
}

/// Runs `cli` to set or clear the status.
pub fn set_status(cli: &Path, status: Option<&BuzzStatus>) -> Result<(), String> {
    let mut child = Command::new(cli)
        .args(status_args(status))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("The buzz command could not be started: {e}"))?;
    let mut stderr = child.stderr.take().ok_or("The buzz command has no error output.")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Buzz took too long to answer. Is Buzz desktop running?".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("The buzz command failed: {e}")),
        }
    };
    let stderr = reader.join().unwrap_or_default();
    if status.success() { Ok(()) } else { Err(explain(status.code(), &stderr)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn workout() -> BuzzStatus {
        BuzzStatus { emoji: "🏋️".into(), text: "Workout\nuntil 18:00".into(), until: 1_800_000_000 }
    }

    #[test]
    fn the_arguments_set_or_clear_the_status() {
        assert_eq!(
            status_args(Some(&workout())),
            ["users", "set-status", "--text", "Workout until 18:00", "--emoji", "🏋️", "--expires", "1800000000"]
        );
        let busy = BuzzStatus { emoji: String::new(), ..workout() };
        assert!(!status_args(Some(&busy)).contains(&"--emoji".to_string()));
        assert_eq!(status_args(None), ["users", "set-status", "--clear"]);
    }

    /// A stand-in for the buzz command: it writes its arguments next to
    /// itself and exits with `code`, printing `stderr` as the real one does.
    fn stand_in(name: &str, code: i32, stderr: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("planminder-buzz-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let seen = dir.join("args.txt");
        let script = dir.join("buzz");
        fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nprintf '%s' '{stderr}' >&2\nexit {code}\n", seen.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        (script, seen)
    }

    #[test]
    fn a_status_is_set_with_the_command() {
        let (script, seen) = stand_in("ok", 0, "");
        set_status(&script, Some(&workout())).unwrap();
        let args = fs::read_to_string(&seen).unwrap();
        assert_eq!(args.lines().collect::<Vec<_>>(), status_args(Some(&workout())));
        fs::remove_dir_all(script.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_failure_says_what_to_do() {
        let (script, _) = stand_in("auth", 3, r#"{"error":"auth","message":"no credentials for this relay"}"#);
        let problem = set_status(&script, None).unwrap_err();
        assert!(problem.contains("no credentials for this relay") && problem.contains("buzz auth desktop pair"), "{problem}");
        fs::remove_dir_all(script.parent().unwrap()).unwrap();

        let (script, _) = stand_in("down", 2, "connection refused");
        let problem = set_status(&script, None).unwrap_err();
        assert!(problem.starts_with("Buzz could not be reached (connection refused)"), "{problem}");
        fs::remove_dir_all(script.parent().unwrap()).unwrap();

        assert!(set_status(Path::new("/nonexistent/buzz"), None).unwrap_err().contains("could not be started"));
    }
}
