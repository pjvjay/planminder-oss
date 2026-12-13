//! Talks to Buzz (https://buzz.xyz) through the `buzz` command that comes
//! with Buzz desktop. Two things are done with it:
//!
//! * **Status.** The command is paired with Buzz desktop once
//!   (`buzz auth desktop pair`) and then acts as the user; PlanMinder never
//!   holds the user's key.
//! * **Alerts.** Buzz never alerts people about messages signed with their
//!   own key, so an alert comes from a bot of its own, "reminderbot": a
//!   key made on this Mac and kept in the keychain. The user adds its public
//!   key as a member of their Buzz community once; the bot then sends them a
//!   direct message when a block rings.
//!
//! What to say is decided in `engine.rs`; this module runs the command and
//! explains a failure.

use crate::engine::BuzzStatus;
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A request that takes longer than this is given up.
const TIMEOUT: Duration = Duration::from_secs(30);
/// The bot's name and description in Buzz.
pub const BOT_NAME: &str = "reminderbot";
const BOT_ABOUT: &str = "Reminds you when a block of your day plan starts.";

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

/// A message may keep its line breaks; other control characters go.
fn message_text(text: &str) -> String {
    text.chars().filter(|c| *c == '\n' || !c.is_control()).collect::<String>().trim().to_string()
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

/// What a failed run means, in words the settings can show. `as_bot` runs
/// were made with PlanMinder's own key, where an auth error means the relay
/// does not know that key yet.
fn explain(code: Option<i32>, stderr: &[u8], as_bot: bool) -> String {
    let said: String = serde_json::from_slice::<CliError>(stderr)
        .map(|e| e.message)
        .unwrap_or_else(|_| String::from_utf8_lossy(stderr).into_owned());
    let said: String = plain(&said).chars().take(200).collect();
    let detail = if said.is_empty() { String::new() } else { format!(" ({said})") };
    match code {
        Some(3) if as_bot => format!(
            "Buzz did not let reminderbot in{detail}. Add its key as a member of your Buzz community (Settings → Buzz alerts shows it)."
        ),
        Some(3) => format!(
            "Buzz did not accept the request{detail}. Pair the buzz command with Buzz desktop once: run `buzz auth desktop pair` in Terminal and approve it in Buzz."
        ),
        Some(2) => format!("Buzz could not be reached{detail}. Is Buzz desktop running and signed in?"),
        Some(code) => format!("The buzz command failed with code {code}{detail}."),
        None => "The buzz command was stopped.".to_string(),
    }
}

/// How the command is run: as the user (through the paired desktop), or as
/// PlanMinder's bot on a given relay. The bot's key goes in the environment,
/// never on the command line.
pub enum Identity<'a> {
    User,
    Bot { secret_hex: &'a str, relay: &'a str },
}

/// Runs `cli` with `args` and returns what it printed.
fn run(cli: &Path, args: &[String], identity: &Identity) -> Result<Vec<u8>, String> {
    let mut command = Command::new(cli);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Only the settings this run means to give.
    for name in ["BUZZ_PRIVATE_KEY", "BUZZ_RELAY_URL", "BUZZ_AUTH_TAG", "BUZZ_OUTPUT_FORMAT"] {
        command.env_remove(name);
    }
    let as_bot = matches!(identity, Identity::Bot { .. });
    if let Identity::Bot { secret_hex, relay } = identity {
        command.env("BUZZ_PRIVATE_KEY", secret_hex).env("BUZZ_RELAY_URL", relay);
    }
    let mut child = command.spawn().map_err(|e| format!("The buzz command could not be started: {e}"))?;
    let readers: Vec<_> = [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter()
        .map(|stream| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut stream) = stream {
                    let _ = stream.read_to_end(&mut bytes);
                }
                bytes
            })
        })
        .collect();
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
    let mut outputs = readers.into_iter().map(|reader| reader.join().unwrap_or_default());
    let (stdout, stderr) = (outputs.next().unwrap_or_default(), outputs.next().unwrap_or_default());
    if status.success() { Ok(stdout) } else { Err(explain(status.code(), &stderr, as_bot)) }
}

/// Sets or clears the user's status.
pub fn set_status(cli: &Path, status: Option<&BuzzStatus>) -> Result<(), String> {
    run(cli, &status_args(status), &Identity::User).map(|_| ())
}

// ---------------------------------------------------------------------------
// The user's paired account
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct Pairing {
    #[serde(default)]
    pubkey: String,
    #[serde(default)]
    relays: Vec<String>,
    #[serde(default)]
    status: String,
}

/// Who the user is in Buzz, and on which relay: from the command's pairing
/// with Buzz desktop. Nothing goes to the relay for this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub pubkey: String,
    pub relay: String,
}

fn account_from_pairings(bytes: &[u8]) -> Result<Account, String> {
    let pairings: Vec<Pairing> =
        serde_json::from_slice(bytes).map_err(|e| format!("The buzz command's pairings were not understood: {e}"))?;
    pairings
        .into_iter()
        .filter(|p| p.status == "accepted" && is_hex_key(&p.pubkey))
        .find_map(|p| p.relays.into_iter().next().map(|relay| Account { pubkey: p.pubkey.to_lowercase(), relay }))
        .ok_or_else(|| {
            "The buzz command is not paired with a running Buzz desktop. Open Buzz, run `buzz auth desktop pair` in Terminal and approve it in Buzz.".into()
        })
}

pub fn paired_account(cli: &Path) -> Result<Account, String> {
    let args = ["auth", "desktop", "list"].map(String::from);
    account_from_pairings(&run(cli, &args, &Identity::User)?)
}

// ---------------------------------------------------------------------------
// PlanMinder's own identity
// ---------------------------------------------------------------------------

fn is_hex_key(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A Nostr key pair: the secret (kept in the keychain) and the public key
/// (shown to the user, and the bot's name on the relay), both hex.
#[derive(Clone, PartialEq, Eq)]
pub struct BotKey {
    pub secret_hex: String,
    pub pubkey_hex: String,
}

impl std::fmt::Debug for BotKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the secret, not even in a test failure.
        write!(f, "BotKey {{ pubkey_hex: {} }}", self.pubkey_hex)
    }
}

/// Reads the secp256k1 key that `openssl ecparam -genkey -outform DER`
/// writes (RFC 5915): the secret, then the public point, whose x coordinate
/// is the Nostr public key (BIP-340). The secret is 32 bytes, but the
/// LibreSSL that comes with macOS leaves out its leading zero bytes (about
/// one key in 256), so a shorter one is padded back to 32.
fn key_from_der(der: &[u8]) -> Result<BotKey, String> {
    const CURVE: [u8; 9] = [0xa0, 0x07, 0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x0a];
    const POINT: [u8; 6] = [0xa1, 0x44, 0x03, 0x42, 0x00, 0x04];
    let unexpected = || "openssl made a key in an unexpected form.".to_string();
    let length = usize::from(*der.get(6).ok_or_else(unexpected)?);
    let shaped = (1..=32).contains(&length)
        && der.len() == 86 + length
        && der[0] == 0x30
        && usize::from(der[1]) == der.len() - 2
        && der[2..6] == [0x02, 0x01, 0x01, 0x04]
        && der[7 + length..16 + length] == CURVE
        && der[16 + length..22 + length] == POINT;
    if !shaped {
        return Err(unexpected());
    }
    let mut secret = [0u8; 32];
    secret[32 - length..].copy_from_slice(&der[7..7 + length]);
    if secret.iter().all(|b| *b == 0) {
        return Err("openssl made an empty key.".into());
    }
    let x = &der[22 + length..54 + length];
    Ok(BotKey { secret_hex: hex(&secret), pubkey_hex: hex(x) })
}

/// A new secp256k1 key from the system's openssl. The key passes through a
/// pipe only; nothing is written to disk here.
pub fn new_bot_key() -> Result<BotKey, String> {
    let output = Command::new("/usr/bin/openssl")
        .args(["ecparam", "-name", "secp256k1", "-genkey", "-noout", "-outform", "DER"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("openssl could not be started: {e}"))?;
    if !output.status.success() {
        return Err("openssl could not make a key.".into());
    }
    key_from_der(&output.stdout)
}

/// The public key as an `npub…` (NIP-19, bech32), as Buzz shows people.
pub fn npub(pubkey_hex: &str) -> Option<String> {
    if !is_hex_key(pubkey_hex) {
        return None;
    }
    let bytes: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&pubkey_hex[2 * i..2 * i + 2], 16).unwrap_or(0)).collect();
    Some(bech32("npub", &bytes))
}

/// BIP-173 bech32 (the checksum NIP-19 uses).
fn bech32(hrp: &str, data: &[u8]) -> String {
    const CHARSET: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
    // 8-bit bytes to 5-bit groups.
    let mut groups = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for byte in data {
        acc = (acc << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            groups.push(((acc >> bits) & 31) as u8);
        }
    }
    if bits > 0 {
        groups.push(((acc << (5 - bits)) & 31) as u8);
    }
    let polymod = |values: &[u8]| -> u32 {
        const GEN: [u32; 5] = [0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
        let mut chk = 1u32;
        for v in values {
            let top = chk >> 25;
            chk = ((chk & 0x1ffffff) << 5) ^ u32::from(*v);
            for (i, g) in GEN.iter().enumerate() {
                if (top >> i) & 1 == 1 {
                    chk ^= g;
                }
            }
        }
        chk
    };
    let mut values: Vec<u8> = hrp.bytes().map(|b| b >> 5).collect();
    values.push(0);
    values.extend(hrp.bytes().map(|b| b & 31));
    values.extend(&groups);
    values.extend([0; 6]);
    let checksum = polymod(&values) ^ 1;
    let mut out = format!("{hrp}1");
    for g in groups.iter().copied().chain((0..6).map(|i| ((checksum >> (5 * (5 - i))) & 31) as u8)) {
        out.push(CHARSET[g as usize] as char);
    }
    out
}

// ---------------------------------------------------------------------------
// Alerts
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct Opened {
    #[serde(default)]
    dm_id: String,
}

/// Gives the bot its name in Buzz, so its messages say "reminderbot".
pub fn set_bot_profile(cli: &Path, bot: &Identity) -> Result<(), String> {
    let args = ["users", "set-profile", "--name", BOT_NAME, "--about", BOT_ABOUT].map(String::from);
    run(cli, &args, bot).map(|_| ())
}

/// The direct-message channel between the bot and `to`: Buzz returns the
/// existing one if there is one.
pub fn open_dm(cli: &Path, bot: &Identity, to: &str) -> Result<String, String> {
    if !is_hex_key(to) {
        return Err("Your Buzz key could not be read from the pairing.".into());
    }
    let args = ["dms", "open", "--pubkey", to].map(String::from);
    let bytes = run(cli, &args, bot)?;
    let opened: Opened = serde_json::from_slice(&bytes).map_err(|_| "Buzz's answer to opening a message was not understood.".to_string())?;
    if opened.dm_id.is_empty() {
        return Err("Buzz did not say which conversation to use.".into());
    }
    Ok(opened.dm_id)
}

/// Sends `text` as the bot into the direct-message channel `dm_id`.
pub fn send_message(cli: &Path, bot: &Identity, dm_id: &str, text: &str) -> Result<(), String> {
    let args: Vec<String> =
        vec!["messages".into(), "send".into(), "--channel".into(), dm_id.into(), "--content".into(), message_text(text)];
    run(cli, &args, bot).map(|_| ())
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

    /// A stand-in for the buzz command: it writes its arguments and the key
    /// it was given next to itself, prints `stdout`, and exits with `code`,
    /// printing `stderr` as the real one does.
    fn stand_in(name: &str, code: i32, stdout: &str, stderr: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("planminder-buzz-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let seen = dir.join("seen.txt");
        let script = dir.join("buzz");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\n{{ printf '%s\\n' \"$@\"; printf 'key=%s relay=%s\\n' \"$BUZZ_PRIVATE_KEY\" \"$BUZZ_RELAY_URL\"; }} > '{}'\nprintf '%s' '{stdout}'\nprintf '%s' '{stderr}' >&2\nexit {code}\n",
                seen.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        (script, seen)
    }

    #[test]
    fn a_status_is_set_as_the_user() {
        let (script, seen) = stand_in("ok", 0, "", "");
        set_status(&script, Some(&workout())).unwrap();
        let seen = fs::read_to_string(&seen).unwrap();
        let mut lines: Vec<&str> = seen.lines().collect();
        // No key and no relay of PlanMinder's own: the paired desktop decides.
        assert_eq!(lines.pop(), Some("key= relay="));
        assert_eq!(lines, status_args(Some(&workout())));
        fs::remove_dir_all(script.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_failure_says_what_to_do() {
        let (script, _) = stand_in("auth", 3, "", r#"{"error":"auth","message":"no credentials for this relay"}"#);
        let problem = set_status(&script, None).unwrap_err();
        assert!(problem.contains("no credentials for this relay") && problem.contains("buzz auth desktop pair"), "{problem}");
        let bot = Identity::Bot { secret_hex: "11", relay: "wss://relay.example" };
        let problem = send_message(&script, &bot, "dm-1", "hi").unwrap_err();
        assert!(problem.contains("Add its key as a member"), "{problem}");
        fs::remove_dir_all(script.parent().unwrap()).unwrap();

        let (script, _) = stand_in("down", 2, "", "connection refused");
        let problem = set_status(&script, None).unwrap_err();
        assert!(problem.starts_with("Buzz could not be reached (connection refused)"), "{problem}");
        fs::remove_dir_all(script.parent().unwrap()).unwrap();

        assert!(set_status(Path::new("/nonexistent/buzz"), None).unwrap_err().contains("could not be started"));
    }

    #[test]
    fn the_paired_account_names_the_user_and_the_relay() {
        let me = "ab".repeat(32);
        let json = format!(
            r#"[{{"instance":"x","pubkey":"{}","relays":[],"status":"accepted"}},{{"instance":"y","pubkey":"{me}","relays":["wss://relay.example"],"status":"rejected"}},{{"instance":"z","pubkey":"{}","relays":["wss://buzz.example.net"],"status":"accepted"}}]"#,
            "cd".repeat(32),
            me.to_uppercase()
        );
        assert_eq!(
            account_from_pairings(json.as_bytes()).unwrap(),
            Account { pubkey: me.clone(), relay: "wss://buzz.example.net".into() }
        );
        assert!(account_from_pairings(b"[]").unwrap_err().contains("buzz auth desktop pair"));
        assert!(account_from_pairings(b"nonsense").is_err());
    }

    #[test]
    fn the_bot_speaks_with_its_own_key_on_the_users_relay() {
        let (script, seen) = stand_in("dm", 0, r#"{"accepted":true,"dm_id":"7f1c-dm","message":""}"#, "");
        let bot = Identity::Bot { secret_hex: "c0ffee", relay: "wss://buzz.example.net" };
        let to = "ab".repeat(32);
        assert_eq!(open_dm(&script, &bot, &to).unwrap(), "7f1c-dm");
        let opened = fs::read_to_string(&seen).unwrap();
        assert_eq!(opened.lines().collect::<Vec<_>>(), ["dms", "open", "--pubkey", to.as_str(), "key=c0ffee relay=wss://buzz.example.net"]);

        send_message(&script, &bot, "7f1c-dm", "🎯 Deep work starts now\nBring notes\u{7}").unwrap();
        let sent = fs::read_to_string(&seen).unwrap();
        assert_eq!(
            sent.lines().collect::<Vec<_>>(),
            ["messages", "send", "--channel", "7f1c-dm", "--content", "🎯 Deep work starts now", "Bring notes", "key=c0ffee relay=wss://buzz.example.net"]
        );
        assert!(open_dm(&script, &bot, "not-a-key").is_err());
        fs::remove_dir_all(script.parent().unwrap()).unwrap();
    }

    /// The uncompressed point 3·G, from the BIP-340 test vectors (secret key 3).
    const THREE_G: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9388f7b0f632de8140fe337e62a37f3566500a99934c2231b6cb9fd7584b8e672";

    /// The DER openssl writes for secret key 3, with the secret in `secret_len` bytes.
    fn der_for_three(secret_len: usize) -> Vec<u8> {
        let mut der = vec![0x30, (84 + secret_len) as u8, 0x02, 0x01, 0x01, 0x04, secret_len as u8];
        der.extend(vec![0u8; secret_len - 1]);
        der.push(3);
        der.extend([0xa0, 0x07, 0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x0a, 0xa1, 0x44, 0x03, 0x42, 0x00, 0x04]);
        der.extend((0..64).map(|i| u8::from_str_radix(&THREE_G[2 * i..2 * i + 2], 16).unwrap()));
        der
    }

    #[test]
    fn a_key_is_read_from_openssls_output() {
        let der = der_for_three(32);
        assert_eq!(der.len(), 118);
        let key = key_from_der(&der).unwrap();
        assert_eq!(key.secret_hex, format!("{}03", "0".repeat(62)));
        assert_eq!(key.pubkey_hex, &THREE_G[..64]);
        // The secret never shows in debug output.
        assert!(!format!("{key:?}").contains(&key.secret_hex));
        assert!(key_from_der(&der[..100]).is_err());
        assert!(key_from_der(&[]).is_err());
    }

    #[test]
    fn a_secret_written_without_its_leading_zeros_is_padded_back() {
        // macOS's LibreSSL writes a secret that starts with a zero byte in 31
        // bytes (117 in all); the key is the same.
        for secret_len in [31, 1] {
            let key = key_from_der(&der_for_three(secret_len)).unwrap();
            assert_eq!(key.secret_hex, format!("{}03", "0".repeat(62)), "{secret_len} bytes");
            assert_eq!(key.pubkey_hex, &THREE_G[..64]);
        }
        let mut wrong = der_for_three(31);
        wrong[1] += 1;
        assert!(key_from_der(&wrong).is_err());
    }

    #[test]
    fn openssl_makes_a_fresh_key_each_time() {
        let (a, b) = (new_bot_key().unwrap(), new_bot_key().unwrap());
        assert!(is_hex_key(&a.secret_hex) && is_hex_key(&a.pubkey_hex));
        assert_ne!(a.secret_hex, b.secret_hex);
        assert_ne!(a.pubkey_hex, b.pubkey_hex);
    }

    #[test]
    fn public_keys_read_as_npub() {
        // The example in NIP-19.
        assert_eq!(
            npub("3bf0c63fcb93463407af97a5e5ee64fa883d107ef9e558472c4eb9aaaefa459d").as_deref(),
            Some("npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6")
        );
        assert_eq!(npub("xyz"), None);
    }
}
