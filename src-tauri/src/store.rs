//! Reads and writes PlanMinder's data: a SQLite database (`planminder.db`)
//! and a small log. Both live in one data folder on this computer.
//!
//! The plan is small (a few rows per day), so the app keeps it in memory as an
//! [`AppState`] and writes the whole of it back in one transaction when
//! something changes.

use crate::model::{
    Account, Activity, AppState, Block, CalendarSource, Provider, Settings, Status, TravelMode, TravelSource, TravelTime,
};
use rusqlite::{params, Connection};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

const DB_FILE: &str = "planminder.db";
const LOG_FILE: &str = "planminder.log";
const MAX_LOG_BYTES: u64 = 512 * 1024;
const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE activities (
    id              TEXT PRIMARY KEY,
    position        INTEGER NOT NULL,
    name            TEXT NOT NULL,
    emoji           TEXT NOT NULL,
    color           TEXT NOT NULL,
    default_minutes INTEGER NOT NULL,
    weekly_target   INTEGER NOT NULL,
    muted           INTEGER NOT NULL,
    note            TEXT NOT NULL,
    location        TEXT NOT NULL
);
CREATE TABLE blocks (
    id              TEXT PRIMARY KEY,
    date            TEXT NOT NULL,
    start_min       INTEGER NOT NULL,
    end_min         INTEGER NOT NULL,
    activity_id     TEXT,
    title           TEXT NOT NULL,
    emoji           TEXT NOT NULL,
    color           TEXT NOT NULL,
    muted           INTEGER NOT NULL,
    note            TEXT NOT NULL,
    status          TEXT NOT NULL,
    ring_count      INTEGER NOT NULL,
    next_ring_at    INTEGER,
    source_calendar TEXT,
    source_event    TEXT,
    join_url        TEXT,
    location        TEXT NOT NULL,
    travel_min      INTEGER
);
CREATE INDEX blocks_by_date ON blocks (date, start_min);
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE calendars (
    key         TEXT PRIMARY KEY,
    position    INTEGER NOT NULL,
    provider    TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    name        TEXT NOT NULL,
    color       TEXT NOT NULL,
    enabled     INTEGER NOT NULL,
    ring        INTEGER NOT NULL
);
CREATE TABLE accounts (
    provider     TEXT PRIMARY KEY,
    email        TEXT NOT NULL,
    connected_at INTEGER NOT NULL,
    last_sync_at INTEGER,
    last_error   TEXT
);
CREATE TABLE travel_times (
    from_place   TEXT NOT NULL,
    to_place     TEXT NOT NULL,
    mode         TEXT NOT NULL,
    minutes      INTEGER,
    source       TEXT NOT NULL,
    detail       TEXT NOT NULL,
    looked_up_at INTEGER NOT NULL,
    PRIMARY KEY (from_place, to_place, mode)
);
";

fn sql(error: rusqlite::Error) -> String {
    format!("The plan database reported: {error}")
}

/// "planned", "google" and so on: the same words the windows use.
fn word<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => text,
        _ => String::new(),
    }
}

fn from_word<T: DeserializeOwned>(text: String, fallback: T) -> T {
    serde_json::from_value(Value::String(text)).unwrap_or(fallback)
}

pub struct Store {
    conn: Connection,
}

impl Store {
    fn prepare(conn: Connection) -> Result<Store, String> {
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0)).map_err(sql)?;
        let store = Store { conn };
        match version {
            0 => {
                // A new database. It starts empty: the first run asks which
                // starter items to add.
                store.conn.execute_batch(SCHEMA).map_err(sql)?;
                store.conn.pragma_update(None, "user_version", SCHEMA_VERSION).map_err(sql)?;
            }
            SCHEMA_VERSION => {}
            other => return Err(format!("The plan database is from a newer PlanMinder (format {other}).")),
        }
        Ok(store)
    }

    pub fn open_file(path: &Path) -> Result<Store, String> {
        Self::prepare(Connection::open(path).map_err(sql)?)
    }

    /// A store that is gone when the app quits.
    pub fn in_memory() -> Result<Store, String> {
        Self::prepare(Connection::open_in_memory().map_err(sql)?)
    }

    pub fn load(&self) -> Result<AppState, String> {
        let mut state = AppState::default();

        let mut statement = self
            .conn
            .prepare(
                "SELECT id, name, emoji, color, default_minutes, weekly_target, muted, note, location
                 FROM activities ORDER BY position",
            )
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(Activity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    emoji: row.get(2)?,
                    color: row.get(3)?,
                    default_minutes: row.get(4)?,
                    weekly_target: row.get(5)?,
                    muted: row.get(6)?,
                    note: row.get(7)?,
                    location: row.get(8)?,
                })
            })
            .map_err(sql)?;
        state.activities = rows.collect::<Result<_, _>>().map_err(sql)?;

        let mut statement = self
            .conn
            .prepare(
                "SELECT id, date, start_min, end_min, activity_id, title, emoji, color, muted, note, status,
                        ring_count, next_ring_at, source_calendar, source_event, join_url, location, travel_min
                 FROM blocks ORDER BY date, start_min, id",
            )
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(Block {
                    id: row.get(0)?,
                    date: row.get(1)?,
                    start_min: row.get(2)?,
                    end_min: row.get(3)?,
                    activity_id: row.get(4)?,
                    title: row.get(5)?,
                    emoji: row.get(6)?,
                    color: row.get(7)?,
                    muted: row.get(8)?,
                    note: row.get(9)?,
                    status: from_word(row.get(10)?, Status::Planned),
                    ring_count: row.get(11)?,
                    next_ring_at: row.get(12)?,
                    source_calendar: row.get(13)?,
                    source_event: row.get(14)?,
                    join_url: row.get(15)?,
                    location: row.get(16)?,
                    travel_min: row.get(17)?,
                })
            })
            .map_err(sql)?;
        state.blocks = rows.collect::<Result<_, _>>().map_err(sql)?;

        // One row per setting; a setting this version does not know is ignored,
        // one the file lacks keeps its default, and so does one whose stored
        // value does not fit it (see `settings_from`).
        let mut statement = self.conn.prepare("SELECT key, value FROM settings").map_err(sql)?;
        let rows = statement
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(sql)?;
        let mut fields = serde_json::Map::new();
        for row in rows {
            let (key, value) = row.map_err(sql)?;
            if let Ok(value) = serde_json::from_str::<Value>(&value) {
                fields.insert(key, value);
            }
        }
        state.settings = settings_from(fields).normalized();

        let mut statement = self
            .conn
            .prepare("SELECT key, provider, calendar_id, name, color, enabled, ring FROM calendars ORDER BY position")
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(CalendarSource {
                    key: row.get(0)?,
                    provider: from_word(row.get(1)?, Provider::Google),
                    calendar_id: row.get(2)?,
                    name: row.get(3)?,
                    color: row.get(4)?,
                    enabled: row.get(5)?,
                    ring: row.get(6)?,
                })
            })
            .map_err(sql)?;
        state.calendars = rows.collect::<Result<_, _>>().map_err(sql)?;

        let mut statement = self
            .conn
            .prepare("SELECT provider, email, connected_at, last_sync_at, last_error FROM accounts ORDER BY provider")
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(Account {
                    provider: from_word(row.get(0)?, Provider::Google),
                    email: row.get(1)?,
                    connected_at: row.get(2)?,
                    last_sync_at: row.get(3)?,
                    last_error: row.get(4)?,
                })
            })
            .map_err(sql)?;
        state.accounts = rows.collect::<Result<_, _>>().map_err(sql)?;

        let mut statement = self
            .conn
            .prepare(
                "SELECT from_place, to_place, mode, minutes, source, detail, looked_up_at
                 FROM travel_times ORDER BY from_place, to_place, mode",
            )
            .map_err(sql)?;
        let rows = statement
            .query_map([], |row| {
                Ok(TravelTime {
                    from: row.get(0)?,
                    to: row.get(1)?,
                    mode: from_word(row.get(2)?, TravelMode::Driving),
                    minutes: row.get(3)?,
                    source: from_word(row.get(4)?, TravelSource::Maps),
                    detail: row.get(5)?,
                    looked_up_at: row.get(6)?,
                })
            })
            .map_err(sql)?;
        state.travel_times = rows.collect::<Result<_, _>>().map_err(sql)?;

        Ok(state)
    }

    /// Replaces what is stored with `state`, all or nothing.
    pub fn save(&mut self, state: &AppState) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(sql)?;
        {
            tx.execute("DELETE FROM activities", []).map_err(sql)?;
            let mut insert = tx
                .prepare(
                    "INSERT INTO activities (id, position, name, emoji, color, default_minutes, weekly_target, muted,
                                             note, location)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(sql)?;
            for (position, a) in state.activities.iter().enumerate() {
                insert
                    .execute(params![
                        a.id,
                        position as i64,
                        a.name,
                        a.emoji,
                        a.color,
                        a.default_minutes,
                        a.weekly_target,
                        a.muted,
                        a.note,
                        a.location,
                    ])
                    .map_err(sql)?;
            }

            tx.execute("DELETE FROM blocks", []).map_err(sql)?;
            let mut insert = tx
                .prepare(
                    "INSERT INTO blocks (id, date, start_min, end_min, activity_id, title, emoji, color, muted, note,
                                         status, ring_count, next_ring_at, source_calendar, source_event, join_url,
                                         location, travel_min)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
                )
                .map_err(sql)?;
            for b in &state.blocks {
                insert
                    .execute(params![
                        b.id,
                        b.date,
                        b.start_min,
                        b.end_min,
                        b.activity_id,
                        b.title,
                        b.emoji,
                        b.color,
                        b.muted,
                        b.note,
                        word(&b.status),
                        b.ring_count,
                        b.next_ring_at,
                        b.source_calendar,
                        b.source_event,
                        b.join_url,
                        b.location,
                        b.travel_min,
                    ])
                    .map_err(sql)?;
            }

            tx.execute("DELETE FROM settings", []).map_err(sql)?;
            let mut insert = tx.prepare("INSERT INTO settings VALUES (?1, ?2)").map_err(sql)?;
            if let Ok(Value::Object(fields)) = serde_json::to_value(&state.settings) {
                for (key, value) in fields {
                    insert.execute(params![key, value.to_string()]).map_err(sql)?;
                }
            }

            tx.execute("DELETE FROM calendars", []).map_err(sql)?;
            let mut insert =
                tx.prepare("INSERT OR REPLACE INTO calendars VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)").map_err(sql)?;
            for (position, c) in state.calendars.iter().enumerate() {
                insert
                    .execute(params![
                        c.key,
                        position as i64,
                        word(&c.provider),
                        c.calendar_id,
                        c.name,
                        c.color,
                        c.enabled,
                        c.ring,
                    ])
                    .map_err(sql)?;
            }

            tx.execute("DELETE FROM accounts", []).map_err(sql)?;
            let mut insert = tx.prepare("INSERT OR REPLACE INTO accounts VALUES (?1, ?2, ?3, ?4, ?5)").map_err(sql)?;
            for a in &state.accounts {
                insert
                    .execute(params![word(&a.provider), a.email, a.connected_at, a.last_sync_at, a.last_error])
                    .map_err(sql)?;
            }

            tx.execute("DELETE FROM travel_times", []).map_err(sql)?;
            let mut insert =
                tx.prepare("INSERT OR REPLACE INTO travel_times VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)").map_err(sql)?;
            for t in &state.travel_times {
                insert
                    .execute(params![t.from, t.to, word(&t.mode), t.minutes, word(&t.source), t.detail, t.looked_up_at])
                    .map_err(sql)?;
            }
        }
        tx.commit().map_err(sql)
    }
}

/// Opens the plan in `dir`. A first run starts empty. A database that cannot
/// be read is set aside under another name, not overwritten, and the app
/// starts with a fresh one.
pub fn open(dir: &Path) -> (Store, AppState) {
    let _ = fs::create_dir_all(dir);
    let path = dir.join(DB_FILE);
    let attempt = |path: &Path| Store::open_file(path).and_then(|store| store.load().map(|state| (store, state)));
    match attempt(&path) {
        Ok(opened) => opened,
        Err(error) => {
            let stamp = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let aside = dir.join(format!("planminder.unreadable-{stamp}.db"));
            let _ = fs::rename(&path, &aside);
            log(dir, &format!("the plan could not be read ({error}); kept as {}", aside.display()));
            attempt(&path).unwrap_or_else(|error| {
                // Still ring and plan for this run, even if nothing can be saved.
                log(dir, &format!("no plan file can be created in {} ({error}); nothing will be saved", dir.display()));
                let store = Store::in_memory().expect("an in-memory database");
                let state = store.load().unwrap_or_default();
                (store, state)
            })
        }
    }
}

/// Appends a line to the log and prints it. The log starts over when it gets large.
pub fn log(dir: &Path, message: &str) {
    let line = format!("{} {message}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    eprint!("{line}");
    let path = dir.join(LOG_FILE);
    if fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    let _ = fs::create_dir_all(dir);
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// The settings from their stored values, one setting at a time. A value that
/// does not fit its setting (a number where a list belongs, say, written by
/// another version or by hand) is left out, so that setting keeps its default
/// and every other setting loads as stored. Reading them all at once would let
/// one such value put every setting back to its default, and the next save
/// would then write those defaults over what the user had chosen.
fn settings_from(fields: serde_json::Map<String, Value>) -> Settings {
    let mut kept = serde_json::Map::new();
    for (key, value) in fields {
        let mut trial = kept.clone();
        trial.insert(key.clone(), value.clone());
        if serde_json::from_value::<Settings>(Value::Object(trial)).is_ok() {
            kept.insert(key, value);
        }
    }
    serde_json::from_value(Value::Object(kept)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("planminder-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn planned_state() -> AppState {
        let mut state = AppState::default();
        state
            .upsert_activity(Activity {
                id: "workout".into(),
                name: "Workout".into(),
                emoji: "🏋️".into(),
                color: "#e8590c".into(),
                default_minutes: 60,
                weekly_target: 3,
                muted: true,
                note: "Bring the \"gym\" bag".into(),
                location: "City Gym, 5 Main St".into(),
            })
            .unwrap();
        state
            .upsert_block(Block {
                id: "b".into(),
                date: "2026-11-23".into(),
                start_min: 420,
                end_min: 480,
                activity_id: Some("workout".into()),
                ..Block::default()
            })
            .unwrap();
        state
            .upsert_block(Block {
                id: "one-off".into(),
                date: "2026-11-23".into(),
                start_min: 600,
                end_min: 660,
                title: "Dentist".into(),
                emoji: "🦷".into(),
                ..Block::default()
            })
            .unwrap();
        state.blocks[0].status = Status::Active;
        state.blocks[0].ring_count = 2;
        state.blocks[1].next_ring_at = Some(1_800_000_123);
        state.settings.set_up = true;
        state.settings.quiet_hours = true;
        state.settings.working_days = vec![0, 1, 2, 3, 4];
        state.settings.holiday_check = false;
        state.calendars.push(CalendarSource {
            key: "microsoft:AAMk=cal-1".into(),
            provider: Provider::Microsoft,
            calendar_id: "AAMk=cal-1".into(),
            name: "Calendar".into(),
            color: "#0078d4".into(),
            enabled: true,
            ring: false,
        });
        state.accounts.push(Account {
            provider: Provider::Microsoft,
            email: "pat@example.com".into(),
            connected_at: 1_800_000_000,
            last_sync_at: Some(1_800_000_600),
            last_error: Some("Microsoft 365 could not give the events (error 429).".into()),
        });
        state.blocks.push(Block {
            id: "cal:microsoft:AAMk=cal-1:evt".into(),
            date: "2026-11-23".into(),
            start_min: 430,
            end_min: 470,
            title: "Planning".into(),
            emoji: "📅".into(),
            color: "#0078d4".into(),
            muted: true,
            source_calendar: Some("microsoft:AAMk=cal-1".into()),
            source_event: Some("evt".into()),
            join_url: Some("https://teams.microsoft.com/l/meetup-join/1".into()),
            location: "Client HQ, 9 Harbour Rd".into(),
            travel_min: Some(35),
            ..Block::default()
        });
        state.settings.home = "12 Elm Road".into();
        state.settings.travel_mode = TravelMode::Transit;
        state.travel_times.push(TravelTime {
            from: "12 elm road".into(),
            to: "client hq, 9 harbour rd".into(),
            mode: TravelMode::Transit,
            minutes: Some(35),
            source: TravelSource::Manual,
            detail: "your own time".into(),
            looked_up_at: 1_800_000_050,
        });
        state.travel_times.push(TravelTime {
            from: "12 elm road".into(),
            to: "sam's place".into(),
            mode: TravelMode::Driving,
            minutes: None,
            source: TravelSource::Maps,
            detail: "Sam's place was not found".into(),
            looked_up_at: 1_800_000_060,
        });
        state.blocks.sort_by(|a, b| (&a.date, a.start_min, &a.id).cmp(&(&b.date, b.start_min, &b.id)));
        state
    }

    #[test]
    fn a_first_run_starts_empty_and_not_set_up() {
        let dir = scratch("first-run");
        let (_store, state) = open(&dir);
        assert!(state.activities.is_empty() && state.blocks.is_empty());
        assert_eq!(state.settings, Settings::default());
        assert!(!state.settings.set_up);
        assert!(dir.join(DB_FILE).is_file());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_plan_survives_a_restart() {
        let dir = scratch("roundtrip");
        let state = planned_state();
        {
            let (mut store, _) = open(&dir);
            store.save(&state).unwrap();
        }
        let (_store, loaded) = open(&dir);
        assert_eq!(loaded, state);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_tables_hold_plain_readable_rows() {
        let mut store = Store::in_memory().unwrap();
        store.save(&planned_state()).unwrap();
        let row: (String, i64, String, String, i64) = store
            .conn
            .query_row(
                "SELECT b.date, b.start_min, b.status, a.name, a.weekly_target
                 FROM blocks b JOIN activities a ON a.id = b.activity_id WHERE b.id = 'b'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(row, ("2026-11-23".into(), 420, "active".into(), "Workout".into(), 3));
        let days: String =
            store.conn.query_row("SELECT value FROM settings WHERE key = 'workingDays'", [], |r| r.get(0)).unwrap();
        assert_eq!(days, "[0,1,2,3,4]");
    }

    #[test]
    fn a_database_from_a_newer_version_is_not_touched() {
        let dir = scratch("newer");
        {
            let conn = Connection::open(dir.join(DB_FILE)).unwrap();
            conn.execute_batch("CREATE TABLE something_new (x); PRAGMA user_version = 99;").unwrap();
        }
        let (_store, state) = open(&dir);
        // The app starts with a fresh plan and keeps the newer file beside it.
        assert!(state.activities.is_empty());
        let kept: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("planminder.unreadable-")).collect();
        assert_eq!(kept.len(), 1);
        let conn = Connection::open(kept[0].path()).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, 99);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_setting_from_another_version_does_not_break_loading() {
        let mut store = Store::in_memory().unwrap();
        store.save(&planned_state()).unwrap();
        store.conn.execute("DELETE FROM settings WHERE key = 'ringSeconds'", []).unwrap();
        store.conn.execute("INSERT INTO settings VALUES ('fromTheFuture', '{\"a\":1}')", []).unwrap();
        store.conn.execute("UPDATE settings SET value = '30' WHERE key = 'fillDays'", []).unwrap();
        let settings = store.load().unwrap().settings;
        assert_eq!(settings.ring_seconds, 45);
        assert_eq!(settings.fill_days, 30);
    }

    #[test]
    fn a_setting_whose_value_does_not_fit_keeps_its_default_and_the_others_load() {
        let mut store = Store::in_memory().unwrap();
        store.save(&planned_state()).unwrap();
        store.conn.execute("UPDATE settings SET value = '\"loud\"' WHERE key = 'ringSeconds'", []).unwrap();
        store.conn.execute("UPDATE settings SET value = '7' WHERE key = 'workingDays'", []).unwrap();
        let state = store.load().unwrap();
        assert_eq!(state.settings.ring_seconds, Settings::default().ring_seconds);
        assert_eq!(state.settings.working_days, Settings::default().working_days);
        // The rest are as the user left them, not the defaults.
        assert!(state.settings.set_up);
        assert!(state.settings.quiet_hours);
        assert!(!state.settings.holiday_check);

        // Saving again keeps them: nothing the user chose is lost.
        store.save(&state).unwrap();
        let again = store.load().unwrap().settings;
        assert!(again.set_up && again.quiet_hours && !again.holiday_check);
    }

    #[test]
    fn an_unreadable_file_is_set_aside_not_lost() {
        let dir = scratch("unreadable");
        fs::write(dir.join(DB_FILE), "this is not a database, it is a note someone saved here").unwrap();
        let (_store, state) = open(&dir);
        assert!(state.activities.is_empty());
        let kept: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("planminder.unreadable-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert!(fs::read_to_string(kept[0].path()).unwrap().starts_with("this is not a database"));
        assert!(dir.join(DB_FILE).is_file());
        fs::remove_dir_all(dir).unwrap();
    }
}
