//! Opening PlanMinder when the user logs in, on macOS.
//!
//! PlanMinder can only ring while it runs, so it offers to start at login. It
//! does that the plain way: a launch agent, a small file in
//! ~/Library/LaunchAgents that tells macOS to open the app at login. Turning
//! it off removes the file. Nothing is changed for the session already
//! running, and no other file is touched.
//!
//! Only an installed app (one inside a `.app` bundle) can be opened this way;
//! a development run has no bundle to open.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

/// Whether PlanMinder opens at login, and whether it can be switched here.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoginItem {
    /// PlanMinder opens when the user logs in.
    pub on: bool,
    /// The switch can be used on this computer and this copy of the app.
    pub available: bool,
    /// Why it cannot be used, or what is unusual, in a sentence.
    pub note: Option<String>,
}

/// Where the launch agent for the app with this bundle identifier lives.
pub fn agent_path(home: &Path, label: &str) -> PathBuf {
    home.join("Library/LaunchAgents").join(format!("{label}.plist"))
}

/// The `.app` bundle the running executable belongs to, if it has one.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

/// Text that may stand in an XML property list.
fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The launch agent: at login, macOS runs `open <the bundle>`.
pub fn agent_text(label: &str, bundle: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{label}</string>
	<key>ProgramArguments</key>
	<array>
		<string>/usr/bin/open</string>
		<string>{bundle}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#,
        label = xml(label),
        bundle = xml(&bundle.to_string_lossy()),
    )
}

/// Whether PlanMinder opens at login. `exe` is the running executable.
pub fn status(home: &Path, label: &str, exe: &Path) -> LoginItem {
    if !cfg!(target_os = "macos") {
        return LoginItem {
            on: false,
            available: false,
            note: Some("Opening at login is only offered on macOS so far.".into()),
        };
    }
    let path = agent_path(home, label);
    let Some(bundle) = bundle_of(exe) else {
        return LoginItem {
            on: path.is_file(),
            available: false,
            note: Some("Only the installed app can open at login, not a development run.".into()),
        };
    };
    match fs::read_to_string(&path) {
        Err(_) => LoginItem { on: false, available: true, note: None },
        Ok(text) if text == agent_text(label, &bundle) => LoginItem { on: true, available: true, note: None },
        // Written for a copy of the app at another place (moved, or another
        // build): it would open that copy, so it does not count as on.
        Ok(_) => LoginItem {
            on: false,
            available: true,
            note: Some("A start-at-login entry for another copy of PlanMinder was found; switching this on replaces it.".into()),
        },
    }
}

/// Switches opening at login on or off, and says how it stands afterwards.
pub fn set(home: &Path, label: &str, exe: &Path, on: bool) -> Result<LoginItem, String> {
    let now = status(home, label, exe);
    if !now.available {
        return Err(now.note.unwrap_or_else(|| "Opening at login is not available here.".into()));
    }
    let path = agent_path(home, label);
    if on {
        let bundle = bundle_of(exe).ok_or("This copy of PlanMinder is not an installed app.")?;
        let dir = path.parent().ok_or("No folder for the start-at-login entry.")?;
        fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
        fs::write(&path, agent_text(label, &bundle)).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    } else {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Could not remove {}: {e}", path.display())),
        }
    }
    Ok(status(home, label, exe))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    const LABEL: &str = "io.github.pjvjay.planminder-oss";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("planminder-login-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn installed() -> PathBuf {
        PathBuf::from("/Applications/PlanMinder.app/Contents/MacOS/planminder")
    }

    #[test]
    fn the_bundle_is_found_from_the_executable() {
        assert_eq!(bundle_of(&installed()), Some(PathBuf::from("/Applications/PlanMinder.app")));
        assert_eq!(bundle_of(Path::new("/Users/me/planminder/src-tauri/target/debug/planminder")), None);
    }

    #[test]
    fn switching_on_writes_an_agent_that_opens_this_app_and_off_removes_it() {
        let home = scratch("on-off");
        assert_eq!(status(&home, LABEL, &installed()), LoginItem { on: false, available: true, note: None });

        let item = set(&home, LABEL, &installed(), true).unwrap();
        assert!(item.on && item.available);
        let text = fs::read_to_string(agent_path(&home, LABEL)).unwrap();
        assert!(text.contains("<string>/usr/bin/open</string>"));
        assert!(text.contains("<string>/Applications/PlanMinder.app</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(text.contains(&format!("<string>{LABEL}</string>")));

        // Switching on twice is fine.
        assert!(set(&home, LABEL, &installed(), true).unwrap().on);

        let item = set(&home, LABEL, &installed(), false).unwrap();
        assert!(!item.on);
        assert!(!agent_path(&home, LABEL).exists());
        // And off twice.
        assert!(!set(&home, LABEL, &installed(), false).unwrap().on);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn an_agent_for_another_copy_does_not_count_as_on() {
        let home = scratch("moved");
        let old = PathBuf::from("/Users/me/Downloads/PlanMinder.app/Contents/MacOS/planminder");
        set(&home, LABEL, &old, true).unwrap();
        let item = status(&home, LABEL, &installed());
        assert!(!item.on && item.available && item.note.is_some());
        // Switching on points it at this copy.
        assert!(set(&home, LABEL, &installed(), true).unwrap().on);
        assert!(fs::read_to_string(agent_path(&home, LABEL)).unwrap().contains("/Applications/PlanMinder.app<"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_development_run_cannot_switch_it() {
        let home = scratch("dev");
        let dev = Path::new("/Users/me/planminder/src-tauri/target/debug/planminder");
        let item = status(&home, LABEL, dev);
        assert!(!item.available && !item.on && item.note.is_some());
        assert!(set(&home, LABEL, dev, true).is_err());
        assert!(!agent_path(&home, LABEL).exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_path_with_markup_characters_is_escaped() {
        let text = agent_text(LABEL, Path::new("/Users/me/Apps & Tools/<Plan>.app"));
        assert!(text.contains("<string>/Users/me/Apps &amp; Tools/&lt;Plan&gt;.app</string>"));
    }

    #[test]
    fn the_agent_is_a_valid_property_list() {
        // plutil is part of macOS: it checks the file the way launchd reads it.
        let home = scratch("lint");
        set(&home, LABEL, &installed(), true).unwrap();
        let out = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(agent_path(&home, LABEL)).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        fs::remove_dir_all(home).unwrap();
    }
}
