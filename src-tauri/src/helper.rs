//! Asks macOS two things through the `planminder-helper` program
//! (helper/helper.swift), which sits next to the app's executable: which app
//! is in front, and how long a trip takes with Apple's maps service.
//!
//! Other systems have no helper yet. There, travel times are not looked up
//! and the ring does not hand the focus back; everything else works.

use serde::Deserialize;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HELPER_NAME: &str = "planminder-helper";
const HELPER_TIMEOUT: Duration = Duration::from_secs(40);

/// The helper, if this build has one.
pub fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join(HELPER_NAME);
    path.is_file().then_some(path)
}

/// Whether travel times can be looked up in this build.
pub fn supported() -> bool {
    cfg!(target_os = "macos") && helper_path().is_some()
}

/// Runs the helper and returns what it printed.
fn run_helper(mut command: Command) -> Result<Vec<u8>, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start the helper: {e}"))?;
    // Read on its own thread while this one watches the clock.
    let mut stdout = child.stdout.take().ok_or("The helper has no output.")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > HELPER_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The helper took too long.".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => return Err(format!("The helper failed: {e}")),
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "The helper's output could not be read.".to_string())?
        .map_err(|e| format!("The helper's output could not be read: {e}"))?;
    if !status.success() {
        return Err(format!("The helper exited with {status}."));
    }
    Ok(bytes)
}

/// A travel time from the maps service.
#[derive(Clone, Debug, PartialEq)]
pub struct TravelEstimate {
    /// `None` when a place was not found or there is no route.
    pub minutes: Option<u32>,
    /// "14 km, to Riverside Library, Springfield", or why there is no time.
    pub detail: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct TravelAnswer {
    minutes: Option<u32>,
    km: Option<f64>,
    to_name: Option<String>,
    error: Option<String>,
}

fn travel_from_answer(bytes: &[u8]) -> Result<TravelEstimate, String> {
    let answer: TravelAnswer =
        serde_json::from_slice(bytes).map_err(|e| format!("The maps helper's answer was not understood: {e}"))?;
    Ok(match (answer.minutes, answer.error) {
        (Some(minutes), _) => {
            let mut detail = answer.km.map(|km| format!("{km:.0} km")).unwrap_or_default();
            if let Some(name) = answer.to_name.filter(|n| !n.is_empty()) {
                detail = if detail.is_empty() { format!("to {name}") } else { format!("{detail}, to {name}") };
            }
            TravelEstimate { minutes: Some(minutes.max(1)), detail }
        }
        (None, error) => TravelEstimate { minutes: None, detail: error.unwrap_or_else(|| "no travel time was found".into()) },
    })
}

/// Asks the Mac's maps service how long it takes to get from `from` to `to`.
/// The two place texts (and `near`, the user's home, if given) are sent to
/// Apple. An `Err` means the question could not be put at all.
pub fn travel_estimate(from: &str, to: &str, mode: crate::model::TravelMode, near: Option<&str>) -> Result<TravelEstimate, String> {
    let helper = helper_path().ok_or("Travel times cannot be looked up in this build.")?;
    let mut command = Command::new(helper);
    command.args(["travel", "--from", from, "--to", to, "--mode", mode.key()]);
    if let Some(near) = near.filter(|n| !n.trim().is_empty()) {
        command.args(["--near", near]);
    }
    travel_from_answer(&run_helper(command)?)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct FrontApp {
    bundle_id: String,
}

fn bundle_id_from_answer(bytes: &[u8]) -> Option<String> {
    let id = serde_json::from_slice::<FrontApp>(bytes).ok()?.bundle_id;
    let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    plain.then_some(id)
}

/// The bundle identifier of the app in front, e.g. `com.apple.Safari`.
pub fn front_app_id() -> Option<String> {
    let mut command = Command::new(helper_path()?);
    command.arg("front");
    bundle_id_from_answer(&run_helper(command).ok()?)
}

/// Brings a running app back to the front, like a click on its Dock icon.
pub fn activate_app(bundle_id: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("/usr/bin/open").arg("-b").arg(bundle_id).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bundle_id;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maps_helpers_answers_are_understood() {
        let found = travel_from_answer(br#"{"minutes":25,"km":14.3,"fromName":"City Gym","toName":"Riverside Library, Springfield"}"#).unwrap();
        assert_eq!(found, TravelEstimate { minutes: Some(25), detail: "14 km, to Riverside Library, Springfield".into() });
        let zero = travel_from_answer(br#"{"minutes":0}"#).unwrap();
        assert_eq!(zero, TravelEstimate { minutes: Some(1), detail: String::new() });
        let missing = travel_from_answer(br#"{"error":"\"Sam's place\" was not found on the map"}"#).unwrap();
        assert_eq!(missing, TravelEstimate { minutes: None, detail: "\"Sam's place\" was not found on the map".into() });
        assert_eq!(travel_from_answer(b"{}").unwrap().minutes, None);
        assert!(travel_from_answer(b"not json").is_err());
    }

    #[test]
    fn only_a_plain_bundle_id_is_taken_for_the_front_app() {
        assert_eq!(bundle_id_from_answer(br#"{"name":"Safari","bundleId":"com.apple.Safari"}"#).as_deref(), Some("com.apple.Safari"));
        assert_eq!(bundle_id_from_answer(br#"{"name":"","bundleId":""}"#), None);
        assert_eq!(bundle_id_from_answer(br#"{"bundleId":"com.x; rm -rf /"}"#), None);
        assert_eq!(bundle_id_from_answer(b"nonsense"), None);
    }

    #[test]
    fn a_helper_that_fails_is_an_error() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exit 3"]);
        assert!(run_helper(command).unwrap_err().contains("exited"));
        // A large answer does not stall the pipe.
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "head -c 400000 /dev/zero"]);
        assert_eq!(run_helper(command).unwrap().len(), 400_000);
    }
}
