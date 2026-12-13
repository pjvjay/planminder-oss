//! Secrets live in the macOS keychain, never in the database, the log or a
//! window: the Google client secret (which the user puts there from
//! Terminal), the sign-in tokens this app receives, and the key of
//! reminderbot, the Buzz identity PlanMinder alerts with, which this app makes.
//!
//! All access goes through `/usr/bin/security`, so the items stay readable
//! after the app is rebuilt. A secret is written through that tool's standard
//! input and read from its standard output; it is never on a command line.

use std::io::Write;
use std::process::{Command, Stdio};

/// Every item uses this service name; the account name says which secret it is.
pub const SERVICE: &str = "PlanMinder";
pub const GOOGLE_CLIENT_SECRET: &str = "google-client-secret";
/// reminderbot's secret key (hex), made by the app.
pub const BUZZ_BOT_KEY: &str = "buzz-bot-key";

pub trait Secrets: Send + Sync {
    /// Whether the item exists, without reading it.
    fn has(&self, account: &str) -> bool;
    fn read(&self, account: &str) -> Option<String>;
    fn write(&self, account: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, account: &str);
}

pub struct Keychain;

#[cfg(target_os = "macos")]
impl Keychain {
    fn find(account: &str, with_secret: bool) -> Option<String> {
        let mut command = Command::new("/usr/bin/security");
        command.args(["find-generic-password", "-s", SERVICE, "-a", account]);
        if with_secret {
            command.arg("-w");
        }
        let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        if !output.status.success() {
            return None;
        }
        if !with_secret {
            return Some(String::new());
        }
        let secret = String::from_utf8(output.stdout).ok()?.trim().to_string();
        (!secret.is_empty()).then_some(secret)
    }

    /// A word for the `security -i` command reader: double-quoted, with `"`
    /// and `\` escaped. Line breaks cannot be expressed and are refused.
    fn quoted(value: &str) -> Result<String, String> {
        if value.chars().any(char::is_control) {
            return Err("a secret may not contain line breaks or control characters".into());
        }
        Ok(format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
    }
}

#[cfg(target_os = "macos")]
impl Secrets for Keychain {
    fn has(&self, account: &str) -> bool {
        Self::find(account, false).is_some()
    }

    fn read(&self, account: &str) -> Option<String> {
        Self::find(account, true)
    }

    fn write(&self, account: &str, secret: &str) -> Result<(), String> {
        let line = format!(
            "add-generic-password -U -s {} -a {} -w {}\n",
            Self::quoted(SERVICE)?,
            Self::quoted(account)?,
            Self::quoted(secret)?
        );
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the keychain tool could not be started ({e})"))?;
        child
            .stdin
            .take()
            .ok_or("the keychain tool has no input")?
            .write_all(line.as_bytes())
            .map_err(|e| format!("the keychain tool did not take the secret ({e})"))?;
        child.wait().map_err(|e| format!("the keychain tool failed ({e})"))?;
        // The tool's exit code does not say whether the command worked.
        if self.read(account).as_deref() == Some(secret) {
            Ok(())
        } else {
            Err("the keychain did not keep the secret".into())
        }
    }

    fn delete(&self, account: &str) {
        let _ = Command::new("/usr/bin/security")
            .args(["delete-generic-password", "-s", SERVICE, "-a", account])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(not(target_os = "macos"))]
impl Secrets for Keychain {
    fn has(&self, _: &str) -> bool {
        false
    }
    fn read(&self, _: &str) -> Option<String> {
        None
    }
    fn write(&self, _: &str, _: &str) -> Result<(), String> {
        Err("Secrets can only be kept in the macOS keychain so far.".into())
    }
    fn delete(&self, _: &str) {}
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Secrets held in memory for a test.
    #[derive(Default)]
    pub struct InMemory(pub Mutex<HashMap<String, String>>);

    impl InMemory {
        pub fn with(items: &[(&str, &str)]) -> InMemory {
            InMemory(Mutex::new(items.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()))
        }
    }

    impl Secrets for InMemory {
        fn has(&self, account: &str) -> bool {
            self.0.lock().unwrap().contains_key(account)
        }
        fn read(&self, account: &str) -> Option<String> {
            self.0.lock().unwrap().get(account).cloned()
        }
        fn write(&self, account: &str, secret: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(account.to_string(), secret.to_string());
            Ok(())
        }
        fn delete(&self, account: &str) {
            self.0.lock().unwrap().remove(account);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn words_for_the_keychain_tool_are_escaped() {
        assert_eq!(Keychain::quoted("plain").unwrap(), "\"plain\"");
        assert_eq!(Keychain::quoted(r#"a"b\c d"#).unwrap(), r#""a\"b\\c d""#);
        // A line break would start a second command.
        assert!(Keychain::quoted("abc\ndelete-keychain").is_err());
    }

    /// Touches the real login keychain, so it only runs when asked for:
    /// `cargo test keychain_round_trip -- --ignored`.
    #[test]
    #[ignore]
    fn keychain_round_trip() {
        let account = "selftest-round-trip";
        let secret = format!("M.C5_x!a*b$c.{}\"quote\\slash end", "t0k3n-_./+=~".repeat(250));
        Keychain.delete(account);
        assert!(!Keychain.has(account));
        Keychain.write(account, &secret).unwrap();
        assert!(Keychain.has(account));
        assert_eq!(Keychain.read(account).as_deref(), Some(secret.as_str()));
        // Writing again replaces the value.
        Keychain.write(account, "second").unwrap();
        assert_eq!(Keychain.read(account).as_deref(), Some("second"));
        Keychain.delete(account);
        assert!(!Keychain.has(account));
        assert_eq!(Keychain.read(account), None);
    }
}
