//! What PlanMinder stores: prepared items, the blocks planned on each day,
//! calendars and travel times, and the settings.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Not started yet; it rings when its time comes.
    #[default]
    Planned,
    /// The ring was answered (or it was started by hand).
    Active,
    Done,
    /// Declined or skipped by hand.
    Skipped,
    /// The rings went unanswered, or its time passed.
    Missed,
}

/// A prepared item in the right-hand pane, e.g. "Workout, 3 times a week".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    pub id: String,
    pub name: String,
    pub emoji: String,
    pub color: String,
    pub default_minutes: u32,
    /// How many times a week it should be planned; 0 means no target.
    pub weekly_target: u32,
    /// Starts without ringing (a notification is posted instead).
    pub muted: bool,
    /// Shown on the ring, e.g. "Bring the gym bag".
    pub note: String,
    /// Where it usually happens: an address or a place name. Empty if nowhere in particular.
    pub location: String,
}

/// One entry in a day's timetable.
///
/// A block made from a prepared item keeps `activity_id` and takes its name,
/// colour and note from that item (see [`AppState::resolve`]). A one-off
/// block has no `activity_id` and uses its own fields.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Block {
    pub id: String,
    /// Local date, `YYYY-MM-DD`.
    pub date: String,
    /// Minutes after local midnight.
    pub start_min: u32,
    pub end_min: u32,
    pub activity_id: Option<String>,
    pub title: String,
    pub emoji: String,
    pub color: String,
    pub muted: bool,
    pub note: String,
    pub status: Status,
    /// Rings so far that nobody answered.
    pub ring_count: u32,
    /// Set by "Running late" and after an unanswered ring (epoch seconds).
    pub next_ring_at: Option<i64>,
    /// For a block filled in from a calendar: the calendar's key
    /// (see [`CalendarSource::key`]) and the event's id there. Such a block
    /// follows the calendar: its time and name are changed there, not here.
    pub source_calendar: Option<String>,
    pub source_event: Option<String>,
    /// The meeting link of a calendar event, if it has one.
    pub join_url: Option<String>,
    /// Where this block happens. For a block from a prepared item an empty
    /// value means "where the item usually happens"; a calendar block carries
    /// the event's location.
    pub location: String,
    /// Travel time to get here, as the user decided: `None` is undecided (a
    /// suggestion may be shown), `Some(0)` is "no travel needed", and
    /// `Some(n)` means leave `n` minutes before the start.
    pub travel_min: Option<u32>,
}

impl Block {
    pub fn from_calendar(&self) -> bool {
        self.source_calendar.is_some()
    }

    /// Minutes before the start at which to leave; 0 without accepted travel time.
    pub fn leave_minutes(&self) -> u32 {
        self.travel_min.unwrap_or(0)
    }
}

/// How the user usually gets from place to place.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum TravelMode {
    #[default]
    Driving,
    Walking,
    Transit,
}

impl TravelMode {
    pub fn key(self) -> &'static str {
        match self {
            TravelMode::Driving => "driving",
            TravelMode::Walking => "walking",
            TravelMode::Transit => "transit",
        }
    }
}

/// Where a travel time came from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TravelSource {
    /// Looked up with the Mac's maps service.
    #[default]
    Maps,
    /// Entered or corrected by the user.
    Manual,
}

/// A remembered travel time between two places, so each pair is looked up once.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TravelTime {
    /// Both places in their compared form (see [`place_key`]).
    pub from: String,
    pub to: String,
    pub mode: TravelMode,
    /// `None` when the maps service could not place one of the two.
    pub minutes: Option<u32>,
    pub source: TravelSource,
    /// "76 km" or the reason there is no time; for display.
    pub detail: String,
    pub looked_up_at: i64,
}

/// A location text as a place to travel to, or `None` if it is not one:
/// empty, a link, or the name of an online meeting.
pub fn real_place(text: &str) -> Option<String> {
    let place: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = place.to_lowercase();
    let online = ["://", "www.", "microsoft teams", "teams meeting", "zoom", "google meet", "meet.google", "webex", "online", "virtual", "phone call", "conference call"];
    if place.is_empty() || online.iter().any(|marker| lower.contains(marker)) {
        return None;
    }
    Some(place)
}

/// Two location texts are the same place if their keys are equal.
pub fn place_key(place: &str) -> String {
    place.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A calendar service the user can sign in to.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Microsoft,
}

impl Provider {
    /// "google" or "microsoft": used in calendar keys and keychain item names.
    pub fn key(self) -> &'static str {
        match self {
            Provider::Google => "google",
            Provider::Microsoft => "microsoft",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Google => "Google",
            Provider::Microsoft => "Microsoft 365",
        }
    }
}

/// One calendar of a signed-in account, and how its events are filled in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CalendarSource {
    /// `<provider>:<calendar id>`, e.g. `google:primary@example.com`.
    pub key: String,
    pub provider: Provider,
    pub calendar_id: String,
    pub name: String,
    pub color: String,
    /// Whether its events are filled into the timetable.
    pub enabled: bool,
    /// Whether its events ring when they start (otherwise they start quietly).
    pub ring: bool,
}

impl CalendarSource {
    pub fn key_for(provider: Provider, calendar_id: &str) -> String {
        format!("{}:{calendar_id}", provider.key())
    }

    /// A calendar of public holidays: its days are checked against meetings,
    /// and its events never become blocks.
    pub fn holidays(&self) -> bool {
        is_holiday_calendar(self.provider, &self.calendar_id, &self.name)
    }
}

/// Google's public holiday calendars have ids such as
/// `en.usa#holiday@group.v.calendar.google.com`; Outlook names the ones it
/// adds "United States holidays" and the like.
pub fn is_holiday_calendar(provider: Provider, calendar_id: &str, name: &str) -> bool {
    let named = name.to_lowercase().contains("holiday");
    match provider {
        Provider::Google => calendar_id.ends_with("#holiday@group.v.calendar.google.com") || named,
        Provider::Microsoft => named,
    }
}

/// A signed-in account. The sign-in tokens are in the keychain, not here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub provider: Provider,
    /// Shown in the settings; empty if the service did not say.
    pub email: String,
    pub connected_at: i64,
    pub last_sync_at: Option<i64>,
    /// Why the last sync failed, if it did.
    pub last_error: Option<String>,
}

/// How many kept meetings are remembered; the oldest go first.
pub const MAX_KEPT_ON_HOLIDAYS: usize = 300;

/// The ranges the window offers for the numbers below; values outside them
/// are brought back inside when the settings are read.
pub const FILL_DAYS: (u32, u32) = (1, 60);
pub const LOOK_AHEAD_DAYS: (u32, u32) = (14, 180);
pub const SYNC_EVERY_MIN: (u32, u32) = (5, 60);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Whether the first-run choice of starter items has been made.
    pub set_up: bool,

    // Rings.
    /// Ring this many minutes before a block starts (0 rings at the start).
    pub ring_lead_min: u32,
    /// How long one ring lasts if nobody answers.
    pub ring_seconds: u32,
    /// Wait this long before ringing again.
    pub re_ring_min: u32,
    /// Unanswered rings before a block counts as missed.
    pub max_rings: u32,
    pub sound: bool,
    /// During quiet hours nothing rings; blocks start quietly.
    pub quiet_hours: bool,
    /// Minutes after midnight. The range may run past midnight (22:00 to 07:00).
    pub quiet_start_min: u32,
    pub quiet_end_min: u32,

    // The week.
    /// 0 = Sunday, 1 = Monday.
    pub week_starts_on: u32,
    /// The days that are working days, 0 = Sunday to 6 = Saturday. Free times
    /// for a meeting on a holiday are looked for on these days only.
    pub working_days: Vec<u32>,

    // Calendars.
    /// The calendar feature: sign-in, filling meetings in, and syncing.
    pub calendar_sync: bool,
    /// How many days, from today, calendar events are filled into the timetable.
    pub fill_days: u32,
    /// How often calendars are read again, in minutes.
    pub sync_every_min: u32,
    /// The client ID of the user's own Google "Desktop app" OAuth client.
    pub google_client_id: String,
    /// The Application (client) ID of the user's own Microsoft Entra app registration.
    pub microsoft_client_id: String,
    /// Its Directory (tenant) ID, or `common`, `organizations` or `consumers`.
    pub microsoft_tenant: String,

    // Holidays.
    /// Point out meetings that fall on a public holiday.
    pub holiday_check: bool,
    /// How far ahead holidays and meetings are read for that, in days.
    pub look_ahead_days: u32,
    /// Meetings on a holiday that the user chose to keep, as
    /// `<calendar key>|<event id>`; they are no longer pointed out.
    pub kept_on_holidays: Vec<String>,

    // Travel.
    /// The travel feature: places, suggested travel time and "time to leave".
    pub travel: bool,
    /// Where the day usually starts (home or office), as an address. Travel to
    /// the first place of a day is counted from here. Empty: not counted.
    pub home: String,
    pub travel_mode: TravelMode,
    /// Look travel times up with the Mac's maps service. The two addresses of
    /// a trip are sent to Apple for that.
    pub travel_lookup: bool,

    // Buzz.
    /// While a block is in progress, show it as the user's Buzz status.
    pub buzz: bool,
    /// Show the block's name in that status; otherwise it says "Busy".
    pub buzz_names: bool,
    /// When a block rings, reminderbot (a Buzz identity of PlanMinder's own)
    /// sends the user a direct message, which Buzz alerts them about.
    pub buzz_alerts: bool,
    /// The public key (hex) of that identity; its secret is in the keychain.
    pub buzz_bot_pubkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            set_up: false,
            ring_lead_min: 0,
            ring_seconds: 45,
            re_ring_min: 2,
            max_rings: 3,
            sound: true,
            quiet_hours: false,
            quiet_start_min: 22 * 60,
            quiet_end_min: 7 * 60,
            week_starts_on: 1,
            working_days: vec![1, 2, 3, 4, 5],
            calendar_sync: true,
            fill_days: 14,
            sync_every_min: 10,
            google_client_id: String::new(),
            microsoft_client_id: String::new(),
            microsoft_tenant: "common".to_string(),
            holiday_check: true,
            look_ahead_days: 60,
            kept_on_holidays: Vec::new(),
            travel: true,
            home: String::new(),
            travel_mode: TravelMode::Driving,
            travel_lookup: true,
            // Off until the user switches it on: a status is seen by others.
            buzz: false,
            buzz_names: true,
            buzz_alerts: false,
            buzz_bot_pubkey: String::new(),
        }
    }
}

impl Settings {
    /// Keeps hand-edited or out-of-range values inside what the scheduler expects.
    pub fn normalized(mut self) -> Settings {
        self.ring_lead_min = self.ring_lead_min.min(30);
        self.ring_seconds = self.ring_seconds.clamp(10, 300);
        self.re_ring_min = self.re_ring_min.clamp(1, 30);
        self.max_rings = self.max_rings.clamp(1, 10);
        self.week_starts_on = self.week_starts_on.min(1);
        self.quiet_start_min = self.quiet_start_min.min(24 * 60 - 1);
        self.quiet_end_min = self.quiet_end_min.min(24 * 60 - 1);
        let mut days: Vec<u32> = self.working_days.iter().copied().filter(|d| *d < 7).collect();
        days.sort_unstable();
        days.dedup();
        self.working_days = days;
        self.fill_days = self.fill_days.clamp(FILL_DAYS.0, FILL_DAYS.1);
        self.sync_every_min = self.sync_every_min.clamp(SYNC_EVERY_MIN.0, SYNC_EVERY_MIN.1);
        // Read at least as far ahead as the timetable is filled.
        self.look_ahead_days = self.look_ahead_days.clamp(LOOK_AHEAD_DAYS.0, LOOK_AHEAD_DAYS.1).max(self.fill_days);
        // These end up in web addresses; anything but the characters such IDs
        // are made of is dropped.
        let id = |text: &str| -> String {
            text.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')).take(200).collect()
        };
        self.google_client_id = id(&self.google_client_id);
        self.microsoft_client_id = id(&self.microsoft_client_id);
        self.microsoft_tenant = id(&self.microsoft_tenant);
        if self.microsoft_tenant.is_empty() {
            self.microsoft_tenant = "common".to_string();
        }
        self.home = clean_location(&self.home);
        let pubkey = self.buzz_bot_pubkey.trim().to_lowercase();
        self.buzz_bot_pubkey = if pubkey.len() == 64 && pubkey.bytes().all(|b| b.is_ascii_hexdigit()) { pubkey } else { String::new() };
        let mut kept: Vec<String> = Vec::new();
        for key in &self.kept_on_holidays {
            let key = key.trim();
            if !key.is_empty() && key.len() <= 1000 && !key.chars().any(char::is_control) && !kept.iter().any(|k| k == key) {
                kept.push(key.to_string());
            }
        }
        let extra = kept.len().saturating_sub(MAX_KEPT_ON_HOLIDAYS);
        kept.drain(..extra);
        self.kept_on_holidays = kept;
        self
    }

    /// Whether `minute` (minutes after local midnight) falls in the quiet hours.
    pub fn in_quiet_hours(&self, minute: u32) -> bool {
        if !self.quiet_hours || self.quiet_start_min == self.quiet_end_min {
            return false;
        }
        if self.quiet_start_min < self.quiet_end_min {
            (self.quiet_start_min..self.quiet_end_min).contains(&minute)
        } else {
            minute >= self.quiet_start_min || minute < self.quiet_end_min
        }
    }

    /// How far ahead calendars are read: as far as the holiday check looks,
    /// or only as far as the timetable is filled when it is off.
    pub fn read_ahead_days(&self) -> u32 {
        if self.holiday_check { self.look_ahead_days.max(self.fill_days) } else { self.fill_days }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppState {
    pub version: u32,
    pub activities: Vec<Activity>,
    pub blocks: Vec<Block>,
    pub settings: Settings,
    pub calendars: Vec<CalendarSource>,
    pub accounts: Vec<Account>,
    pub travel_times: Vec<TravelTime>,
}

impl Default for AppState {
    fn default() -> Self {
        AppState {
            version: 1,
            activities: Vec::new(),
            blocks: Vec::new(),
            settings: Settings::default(),
            calendars: Vec::new(),
            accounts: Vec::new(),
            travel_times: Vec::new(),
        }
    }
}

/// How a block looks and rings, after following its prepared item.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub title: String,
    pub emoji: String,
    pub color: String,
    pub muted: bool,
    pub note: String,
}

pub const MIN_BLOCK_MINUTES: u32 = 5;
/// The longest travel time that can be set for a block.
pub const MAX_TRAVEL_MINUTES: u32 = 6 * 60;

impl AppState {
    pub fn activity(&self, id: &str) -> Option<&Activity> {
        self.activities.iter().find(|a| a.id == id)
    }

    /// Where a block happens: its own location, else its prepared item's.
    pub fn location_of(&self, block: &Block) -> String {
        if !block.location.trim().is_empty() {
            return block.location.trim().to_string();
        }
        block
            .activity_id
            .as_deref()
            .and_then(|id| self.activity(id))
            .map(|a| a.location.trim().to_string())
            .unwrap_or_default()
    }

    pub fn resolve(&self, block: &Block) -> Rules {
        match block.activity_id.as_deref().and_then(|id| self.activity(id)) {
            Some(a) => Rules {
                title: a.name.clone(),
                emoji: a.emoji.clone(),
                color: a.color.clone(),
                muted: a.muted,
                note: a.note.clone(),
            },
            None => Rules {
                title: block.title.clone(),
                emoji: block.emoji.clone(),
                color: block.color.clone(),
                muted: block.muted,
                note: block.note.clone(),
            },
        }
    }

    /// Adds or replaces a prepared item.
    pub fn upsert_activity(&mut self, mut activity: Activity) -> Result<(), String> {
        activity.name = activity.name.trim().to_string();
        if activity.id.trim().is_empty() {
            return Err("The item has no id.".into());
        }
        if activity.name.is_empty() {
            return Err("Give the item a name.".into());
        }
        activity.default_minutes = activity.default_minutes.clamp(MIN_BLOCK_MINUTES, 12 * 60);
        activity.weekly_target = activity.weekly_target.min(21);
        activity.location = clean_location(&activity.location);
        match self.activities.iter_mut().find(|a| a.id == activity.id) {
            Some(existing) => *existing = activity,
            None => self.activities.push(activity),
        }
        Ok(())
    }

    /// Removes a prepared item. Blocks already planned from it stay in the
    /// timetable as one-off blocks with the item's name and note.
    pub fn delete_activity(&mut self, id: &str) {
        let Some(index) = self.activities.iter().position(|a| a.id == id) else {
            return;
        };
        let activity = self.activities.remove(index);
        for block in self.blocks.iter_mut() {
            if block.activity_id.as_deref() == Some(id) {
                block.activity_id = None;
                block.title = activity.name.clone();
                block.emoji = activity.emoji.clone();
                block.color = activity.color.clone();
                block.muted = activity.muted;
                block.note = activity.note.clone();
                if block.location.trim().is_empty() {
                    block.location = activity.location.clone();
                }
            }
        }
    }

    /// Adds or replaces a block. Blocks on one day may not overlap, because
    /// the scheduler rings for one block at a time. Moving a block to a new
    /// time makes it "planned" again so that it rings at the new time.
    pub fn upsert_block(&mut self, mut block: Block) -> Result<(), String> {
        if block.id.trim().is_empty() {
            return Err("The block has no id.".into());
        }
        if block.from_calendar() || self.blocks.iter().any(|b| b.id == block.id && b.from_calendar()) {
            return Err("This block comes from a calendar. Change it there; it follows at the next sync.".into());
        }
        if !valid_date(&block.date) {
            return Err(format!("\"{}\" is not a date (expected YYYY-MM-DD).", block.date));
        }
        if block.end_min > 24 * 60 || block.start_min >= block.end_min {
            return Err("The block must start before it ends, within one day.".into());
        }
        if block.end_min - block.start_min < MIN_BLOCK_MINUTES {
            return Err(format!("A block is at least {MIN_BLOCK_MINUTES} minutes long."));
        }
        if let Some(id) = block.activity_id.as_deref() {
            if self.activity(id).is_none() {
                return Err("The block's prepared item no longer exists.".into());
            }
        } else if block.title.trim().is_empty() {
            return Err("Give the block a name.".into());
        }
        // Calendar blocks are not in the way: a calendar can double-book, and
        // the timetable shows such blocks side by side.
        if let Some(other) = self.blocks.iter().find(|o| {
            o.id != block.id
                && !o.from_calendar()
                && o.date == block.date
                && o.start_min < block.end_min
                && block.start_min < o.end_min
        }) {
            let title = self.resolve(other).title;
            return Err(format!("That time overlaps \"{title}\"."));
        }
        block.title = block.title.trim().to_string();
        block.location = clean_location(&block.location);
        block.travel_min = block.travel_min.map(|minutes| minutes.min(MAX_TRAVEL_MINUTES));
        match self.blocks.iter_mut().find(|b| b.id == block.id) {
            Some(existing) => {
                let moved = existing.date != block.date
                    || existing.start_min != block.start_min
                    || existing.end_min != block.end_min;
                if moved {
                    block.status = Status::Planned;
                    block.ring_count = 0;
                    block.next_ring_at = None;
                } else {
                    // The scheduler owns these; a stale copy from the window must not undo them.
                    block.status = existing.status;
                    block.ring_count = existing.ring_count;
                    block.next_ring_at = existing.next_ring_at;
                }
                // Somewhere else now: what was decided about getting there no longer holds.
                if place_key(&existing.location) != place_key(&block.location) {
                    block.travel_min = None;
                }
                *existing = block;
            }
            None => {
                block.status = Status::Planned;
                block.ring_count = 0;
                block.next_ring_at = None;
                self.blocks.push(block);
            }
        }
        Ok(())
    }

    /// Removes a block. A calendar block would only come back at the next
    /// sync, so it is marked skipped instead.
    pub fn delete_block(&mut self, id: &str) {
        if let Some(block) = self.blocks.iter_mut().find(|b| b.id == id && b.from_calendar()) {
            block.status = Status::Skipped;
            return;
        }
        self.blocks.retain(|b| b.id != id);
    }
}

/// A location as typed, with stray spaces and control characters removed.
pub fn clean_location(text: &str) -> String {
    let plain: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

fn valid_date(date: &str) -> bool {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok() && date.len() == 10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(id: &str, start: u32, end: u32) -> Block {
        Block {
            id: id.into(),
            date: "2026-11-23".into(),
            start_min: start,
            end_min: end,
            title: "One-off".into(),
            ..Block::default()
        }
    }

    fn workout() -> Activity {
        Activity {
            id: "workout".into(),
            name: "Workout".into(),
            emoji: "🏋️".into(),
            color: "#e8590c".into(),
            default_minutes: 60,
            weekly_target: 3,
            note: "Bring the gym bag".into(),
            ..Activity::default()
        }
    }

    #[test]
    fn blocks_on_one_day_cannot_overlap() {
        let mut state = AppState::default();
        state.upsert_block(block("a", 540, 600)).unwrap();
        let error = state.upsert_block(block("b", 570, 630)).unwrap_err();
        assert!(error.contains("overlaps"), "{error}");
        // Touching ends are fine, and so is the same time on another day.
        state.upsert_block(block("c", 600, 660)).unwrap();
        let mut other_day = block("d", 540, 600);
        other_day.date = "2026-11-24".into();
        state.upsert_block(other_day).unwrap();
        assert_eq!(state.blocks.len(), 3);
    }

    #[test]
    fn bad_times_and_dates_are_refused() {
        let mut state = AppState::default();
        assert!(state.upsert_block(block("a", 600, 600)).is_err());
        assert!(state.upsert_block(block("a", 600, 602)).is_err());
        assert!(state.upsert_block(block("a", 1400, 1500)).is_err());
        let mut bad_date = block("a", 540, 600);
        bad_date.date = "23/11/2026".into();
        assert!(state.upsert_block(bad_date).is_err());
        let mut unnamed = block("a", 540, 600);
        unnamed.title = "  ".into();
        assert!(state.upsert_block(unnamed).is_err());
        assert!(state.blocks.is_empty());
    }

    #[test]
    fn moving_a_block_makes_it_ring_again_but_an_edit_keeps_its_status() {
        let mut state = AppState::default();
        state.upsert_block(block("a", 540, 600)).unwrap();
        state.blocks[0].status = Status::Missed;
        state.blocks[0].ring_count = 3;

        // The window sends back a stale "planned" copy with a new name only.
        let mut renamed = block("a", 540, 600);
        renamed.title = "Renamed".into();
        state.upsert_block(renamed).unwrap();
        assert_eq!(state.blocks[0].status, Status::Missed);
        assert_eq!(state.blocks[0].ring_count, 3);
        assert_eq!(state.blocks[0].title, "Renamed");

        state.upsert_block(block("a", 660, 720)).unwrap();
        assert_eq!(state.blocks[0].status, Status::Planned);
        assert_eq!(state.blocks[0].ring_count, 0);
    }

    #[test]
    fn a_block_follows_its_prepared_item_and_survives_its_removal() {
        let mut state = AppState::default();
        state.upsert_activity(workout()).unwrap();
        let mut planned = block("a", 540, 600);
        planned.activity_id = Some("workout".into());
        planned.title = String::new();
        state.upsert_block(planned).unwrap();
        assert_eq!(state.resolve(&state.blocks[0]).title, "Workout");
        assert_eq!(state.resolve(&state.blocks[0]).note, "Bring the gym bag");

        state.delete_activity("workout");
        assert_eq!(state.blocks[0].activity_id, None);
        assert_eq!(state.resolve(&state.blocks[0]).title, "Workout");
        assert_eq!(state.resolve(&state.blocks[0]).note, "Bring the gym bag");
    }

    #[test]
    fn a_block_cannot_point_at_a_missing_item() {
        let mut state = AppState::default();
        let mut planned = block("a", 540, 600);
        planned.activity_id = Some("gone".into());
        assert!(state.upsert_block(planned).is_err());
    }

    #[test]
    fn a_calendar_block_may_overlap_and_is_changed_only_in_the_calendar() {
        let mut state = AppState::default();
        let mut meeting = block("cal:google:work:evt1", 540, 600);
        meeting.source_calendar = Some("google:work".into());
        meeting.source_event = Some("evt1".into());
        state.blocks.push(meeting.clone());

        // A block of the user's own may sit on top of a meeting.
        state.upsert_block(block("mine", 570, 630)).unwrap();
        // But the meeting itself cannot be moved or renamed from the planner.
        let mut moved = meeting.clone();
        moved.start_min = 600;
        moved.end_min = 660;
        assert!(state.upsert_block(moved).unwrap_err().contains("comes from a calendar"));
        let mut disguised = block("cal:google:work:evt1", 600, 660);
        disguised.title = "Not a meeting".into();
        assert!(state.upsert_block(disguised).is_err());

        // Removing it marks it skipped, so the next sync does not bring it back as planned.
        state.delete_block("cal:google:work:evt1");
        let kept = state.blocks.iter().find(|b| b.id == "cal:google:work:evt1").unwrap();
        assert_eq!(kept.status, Status::Skipped);
        state.delete_block("mine");
        assert_eq!(state.blocks.len(), 1);
    }

    #[test]
    fn registration_ids_keep_only_id_characters() {
        let settings = Settings {
            google_client_id: " 1234-abc.apps.googleusercontent.com\n&x=1 ".into(),
            microsoft_client_id: "00000000-1111-2222-3333-444444444444".into(),
            microsoft_tenant: "  ".into(),
            ..Settings::default()
        }
        .normalized();
        assert_eq!(settings.google_client_id, "1234-abc.apps.googleusercontent.comx1");
        assert_eq!(settings.microsoft_client_id, "00000000-1111-2222-3333-444444444444");
        assert_eq!(settings.microsoft_tenant, "common");
        let tenant = Settings { microsoft_tenant: "contoso.onmicrosoft.com/../x?y".into(), ..Settings::default() }.normalized();
        assert_eq!(tenant.microsoft_tenant, "contoso.onmicrosoft.com..xy");
    }

    #[test]
    fn a_block_happens_where_it_says_or_where_its_item_usually_does() {
        let mut state = AppState::default();
        state.upsert_activity(Activity { location: "  City Gym,\n 5 Main St ".into(), ..workout() }).unwrap();
        let mut planned = block("w", 540, 600);
        planned.activity_id = Some("workout".into());
        planned.title = String::new();
        assert_eq!(state.location_of(&planned), "City Gym, 5 Main St");
        planned.location = "Hotel gym".into();
        assert_eq!(state.location_of(&planned), "Hotel gym");
        assert_eq!(state.location_of(&block("one-off", 600, 660)), "");

        // A block keeps its place when its item is removed.
        planned.location = String::new();
        state.upsert_block(planned).unwrap();
        state.delete_activity("workout");
        assert_eq!(state.blocks[0].location, "City Gym, 5 Main St");
    }

    #[test]
    fn online_meetings_and_links_are_not_places() {
        assert_eq!(real_place("  City Gym,   5 Main St "), Some("City Gym, 5 Main St".into()));
        assert_eq!(real_place("Riverside Library"), Some("Riverside Library".into()));
        for not_a_place in ["", "   ", "Microsoft Teams Meeting", "https://zoom.us/j/123", "Zoom", "Google Meet", "meet.google.com/abc", "Online", "www.example.com/room", "Phone call"] {
            assert_eq!(real_place(not_a_place), None, "{not_a_place:?}");
        }
        assert_eq!(place_key("  City  GYM, 5 Main St"), place_key("city gym, 5 main st "));
        assert_ne!(place_key("City Gym"), place_key("City Gym 2"));
    }

    #[test]
    fn a_new_place_reopens_the_travel_decision() {
        let mut state = AppState::default();
        let mut visit = block("visit", 600, 660);
        visit.location = "Library".into();
        visit.travel_min = Some(20);
        state.upsert_block(visit.clone()).unwrap();
        // The same place written differently: the decision stays.
        visit.location = "  library ".into();
        state.upsert_block(visit.clone()).unwrap();
        assert_eq!(state.blocks[0].travel_min, Some(20));
        visit.location = "Museum".into();
        state.upsert_block(visit).unwrap();
        assert_eq!(state.blocks[0].travel_min, None);
    }

    #[test]
    fn travel_time_on_a_block_is_kept_in_range() {
        let mut state = AppState::default();
        let mut far = block("far", 540, 600);
        far.travel_min = Some(100_000);
        far.location = "Somewhere\tfar".into();
        state.upsert_block(far).unwrap();
        assert_eq!(state.blocks[0].travel_min, Some(MAX_TRAVEL_MINUTES));
        assert_eq!(state.blocks[0].location, "Somewhere far");
        assert_eq!(state.blocks[0].leave_minutes(), 360);
        assert_eq!(block("x", 0, 60).leave_minutes(), 0);
    }

    #[test]
    fn settings_are_kept_in_range() {
        let settings = Settings {
            ring_seconds: 5000,
            max_rings: 0,
            week_starts_on: 9,
            working_days: vec![5, 1, 9, 1, 3],
            fill_days: 0,
            look_ahead_days: 1000,
            sync_every_min: 1,
            ..Settings::default()
        }
        .normalized();
        assert_eq!(settings.ring_seconds, 300);
        assert_eq!(settings.max_rings, 1);
        assert_eq!(settings.week_starts_on, 1);
        assert_eq!(settings.working_days, vec![1, 3, 5]);
        assert_eq!((settings.fill_days, settings.look_ahead_days, settings.sync_every_min), (1, 180, 5));
        // The look-ahead never falls short of the days filled in.
        let short = Settings { fill_days: 45, look_ahead_days: 20, ..Settings::default() }.normalized();
        assert_eq!(short.look_ahead_days, 45);
    }

    #[test]
    fn the_holiday_check_decides_how_far_calendars_are_read() {
        let settings = Settings::default();
        assert_eq!(settings.read_ahead_days(), 60);
        let off = Settings { holiday_check: false, ..Settings::default() };
        assert_eq!(off.read_ahead_days(), 14);
    }

    #[test]
    fn a_new_install_starts_with_every_feature_on_and_nothing_set_up() {
        let settings = Settings::default();
        assert!(settings.calendar_sync && settings.holiday_check && settings.travel);
        // Nothing is shown to others until the user says so.
        assert!(!settings.buzz && settings.buzz_names && !settings.buzz_alerts);
        assert!(!settings.set_up);
        assert_eq!(settings.working_days, vec![1, 2, 3, 4, 5]);
        assert!(AppState::default().activities.is_empty());
    }

    #[test]
    fn quiet_hours_may_run_past_midnight() {
        let mut settings = Settings { quiet_hours: true, quiet_start_min: 22 * 60, quiet_end_min: 7 * 60, ..Settings::default() };
        assert!(settings.in_quiet_hours(23 * 60));
        assert!(settings.in_quiet_hours(0));
        assert!(settings.in_quiet_hours(6 * 60 + 59));
        assert!(!settings.in_quiet_hours(7 * 60));
        assert!(!settings.in_quiet_hours(12 * 60));

        settings.quiet_start_min = 13 * 60;
        settings.quiet_end_min = 14 * 60;
        assert!(settings.in_quiet_hours(13 * 60 + 30));
        assert!(!settings.in_quiet_hours(14 * 60));

        settings.quiet_hours = false;
        assert!(!settings.in_quiet_hours(13 * 60 + 30));
    }

    #[test]
    fn state_written_by_the_window_reads_back() {
        let json = r##"{"version":1,"activities":[{"id":"a","name":"Read","emoji":"📚","color":"#123456",
            "defaultMinutes":45,"weeklyTarget":2,"note":""}],
            "blocks":[{"id":"b","date":"2026-11-23","startMin":540,"endMin":585,"activityId":"a","status":"active"}],
            "settings":{"travel":false,"workingDays":[0,6]}}"##;
        let state: AppState = serde_json::from_str(json).unwrap();
        assert_eq!(state.activities[0].default_minutes, 45);
        assert_eq!(state.blocks[0].status, Status::Active);
        assert!(!state.settings.travel);
        assert_eq!(state.settings.working_days, vec![0, 6]);
        // Fields the file leaves out keep their defaults.
        assert_eq!(state.settings.ring_seconds, 45);
        assert!(state.settings.calendar_sync);
    }
}
