//! PlanMinder: a daily timetable that rings like an incoming call when a block
//! starts.
//!
//! This file is the app shell: windows, the menu-bar icon, the commands the
//! two windows call, and the once-a-second scheduler loop. The decisions live
//! in `engine.rs` (rings), `oauth.rs` (signing in to Google and Microsoft),
//! `calendars.rs` (filling calendar events into the timetable, and holidays),
//! `travel.rs` (getting from one place to the next) and `buzz.rs` (the
//! user's Buzz status).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod buzz;
mod calendars;
mod engine;
mod helper;
mod http;
mod login;
mod model;
mod oauth;
mod secrets;
mod store;
mod travel;

use engine::{BlockAction, Clock, Effect, Response, Ring, Runtime};
use http::Curl;
use model::{Account, Activity, AppState, Block, CalendarSource, Provider, Settings};
use secrets::{Keychain, Secrets};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use store::Store;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

const APP_NAME: &str = "PlanMinder";
const RING_WINDOW: &str = "ring";
const MAIN_WINDOW: &str = "main";
/// How long an answer to "is the Google client secret there?" is reused
/// before asking the keychain again.
const KEY_CHECK_EVERY: Duration = Duration::from_secs(30);
/// How long the user has to finish a sign-in in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

struct Inner {
    state: AppState,
    rt: Runtime,
}

/// The plan and the scheduler's state, shared by the scheduler thread, the
/// background threads and the window commands.
#[derive(Clone)]
struct Shared {
    inner: Arc<Mutex<Inner>>,
    store: Arc<Mutex<Store>>,
    dir: Arc<PathBuf>,
    /// The app that was in front when the ring appeared, to go back to afterwards.
    interrupted_app: Arc<Mutex<Option<String>>>,
    /// When calendars were last read (scheduler ticks), for the sync interval.
    last_sync_tick: Arc<Mutex<Option<u64>>>,
    /// Access tokens, in memory only, with the time each stops being used.
    access_tokens: Arc<Mutex<HashMap<Provider, (String, Instant)>>>,
    /// A sign-in is waiting for the browser, and the last one's error if it failed.
    signing_in: Arc<Mutex<Option<Provider>>>,
    sign_in_error: Arc<Mutex<Option<(Provider, String)>>>,
    /// Held while calendars are being read, so that two syncs never overlap.
    syncing: Arc<Mutex<()>>,
    /// Held while travel times are being looked up.
    looking_up_travel: Arc<Mutex<()>>,
    google_secret_seen: Arc<Mutex<Option<(Instant, bool)>>>,
    /// Holidays and meetings of the coming weeks, from the last sync.
    ahead: Arc<Mutex<calendars::Ahead>>,
    /// Buzz alerts: the conversation used, and how the last one went.
    buzz_alerts: Arc<Mutex<AlertState>>,
}

/// What is remembered about sending Buzz alerts while the app runs.
#[derive(Default)]
struct AlertState {
    /// The direct-message channel, for (relay, the user's key).
    dm: Option<(String, String, String)>,
    /// The bot's name was set on this relay.
    profile_on: Option<String>,
    /// When the last alert went out, and why the last one failed.
    sent_at: Option<i64>,
    problem: Option<String>,
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic in one thread must not stop the rings for good.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        guard(&self.inner)
    }

    /// Whether the Google client secret is in the keychain (it is not read here).
    fn has_google_secret(&self) -> bool {
        let mut seen = guard(&self.google_secret_seen);
        match *seen {
            Some((at, found)) if at.elapsed() < KEY_CHECK_EVERY => found,
            _ => {
                let found = Keychain.has(secrets::GOOGLE_CLIENT_SECRET);
                *seen = Some((Instant::now(), found));
                found
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeView {
    now: i64,
    today: String,
    /// The block whose time it is now, whatever its status.
    current_block_id: Option<String>,
    /// The pause switch.
    paused_until: Option<i64>,
    quiet_now: bool,
    /// Whether travel times can be looked up in this build (macOS with the helper).
    maps_supported: bool,
    /// The `buzz` command is installed.
    buzz_cli: bool,
    /// What the Buzz status says now, as PlanMinder set it.
    buzz_showing: Option<String>,
    /// Why the Buzz status could not be set last time.
    buzz_problem: Option<String>,
    /// reminderbot's public key, as an `npub…`, once it was made.
    buzz_bot_npub: Option<String>,
    /// When the last Buzz alert went out, and why the last one failed.
    buzz_alert_sent_at: Option<i64>,
    buzz_alert_problem: Option<String>,
    /// A sign-in that is waiting for the user in the browser.
    signing_in: Option<Provider>,
    /// Why the last sign-in did not work, and for which service.
    sign_in_error: Option<(Provider, String)>,
    syncing: bool,
    google_secret: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppView {
    activities: Vec<Activity>,
    blocks: Vec<Block>,
    settings: Settings,
    calendars: Vec<CalendarSource>,
    accounts: Vec<Account>,
    /// Where getting from one block to the next needs time.
    legs: Vec<travel::Leg>,
    /// Public holidays of the coming weeks, from calendars that are switched on.
    holidays: Vec<calendars::Holiday>,
    /// Meetings of the coming weeks, to be checked against the holidays.
    meetings: Vec<calendars::Meeting>,
    /// The last day holidays and meetings are read for.
    look_ahead_until: String,
    /// The keys of the calendars that are holiday calendars.
    holiday_calendars: Vec<String>,
    runtime: RuntimeView,
}

fn notify(app: &AppHandle, shared: &Shared, title: &str, body: &str) {
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        store::log(&shared.dir, &format!("could not post a notification: {error}"));
    }
}

/// Carries out what the engine decided. Must be called without the lock held.
fn carry_out(app: &AppHandle, shared: &Shared, effects: Vec<Effect>) {
    if effects.is_empty() {
        return;
    }
    let mut save = false;
    let mut ring_changed = false;
    for effect in effects {
        match effect {
            Effect::Save => save = true,
            Effect::RingChanged => ring_changed = true,
            Effect::BuzzStatus(wanted) => publish_buzz_status(app.clone(), shared.clone(), wanted),
            Effect::BuzzAlert(text) => {
                let (app, shared) = (app.clone(), shared.clone());
                std::thread::spawn(move || {
                    let _ = send_buzz_alert(&shared, &text);
                    let _ = app.emit("state-changed", ());
                });
            }
            Effect::Notify { title, body } => {
                store::log(&shared.dir, &format!("notification: {title}"));
                notify(app, shared, &title, &body);
            }
        }
    }
    if save {
        let snapshot = shared.lock().state.clone();
        if let Err(error) = guard(&shared.store).save(&snapshot) {
            store::log(&shared.dir, &error);
        }
    }
    if ring_changed {
        let ring = shared.lock().rt.ring.clone();
        match &ring {
            Some(ring) => store::log(&shared.dir, &format!("ring {:?}: {}", ring.kind, ring.title)),
            None => store::log(&shared.dir, "ring closed"),
        }
        sync_ring_window(app, shared, ring);
    }
    if save || ring_changed {
        let _ = app.emit("state-changed", ());
    }
}

/// Sets or clears the Buzz status on another thread, then tells the engine
/// how it went. The log says that it happened, not what the status says.
fn publish_buzz_status(app: AppHandle, shared: Shared, wanted: Option<engine::BuzzStatus>) {
    std::thread::spawn(move || {
        let outcome = match buzz::cli_path() {
            Some(cli) => buzz::set_status(&cli, wanted.as_ref()),
            None => Err("The buzz command was not found. Install Buzz desktop from buzz.xyz; its command comes with it.".into()),
        };
        match &outcome {
            Ok(()) => store::log(&shared.dir, if wanted.is_some() { "buzz status set" } else { "buzz status cleared" }),
            Err(problem) => store::log(&shared.dir, &format!("buzz status not changed: {problem}")),
        }
        {
            let mut inner = shared.lock();
            engine::buzz_finished(&mut inner.rt, &Clock::system(), wanted, outcome);
        }
        let _ = app.emit("state-changed", ());
    });
}

/// Sends `text` to the user as a direct message from reminderbot, the Buzz
/// identity PlanMinder alerts with, on the relay the paired `buzz` command uses. The log says that
/// it happened, not what it said.
fn send_buzz_alert(shared: &Shared, text: &str) -> Result<(), String> {
    let outcome = (|| {
        let cli = buzz::cli_path()
            .ok_or("The buzz command was not found. Install Buzz desktop from buzz.xyz; its command comes with it.")?;
        let me = buzz::paired_account(&cli)?;
        let secret = Keychain
            .read(secrets::BUZZ_BOT_KEY)
            .ok_or("reminderbot has not been made yet. Open Settings → Buzz alerts to make it.")?;
        let bot = buzz::Identity::Bot { secret_hex: &secret, relay: &me.relay };
        let (profile_on, cached) = {
            let state = guard(&shared.buzz_alerts);
            let cached = state.dm.clone().filter(|(relay, to, _)| *relay == me.relay && *to == me.pubkey).map(|(_, _, dm)| dm);
            (state.profile_on.clone(), cached)
        };
        if profile_on.as_deref() != Some(me.relay.as_str()) {
            buzz::set_bot_profile(&cli, &bot)?;
            guard(&shared.buzz_alerts).profile_on = Some(me.relay.clone());
        }
        let dm = match cached {
            Some(dm) => dm,
            None => buzz::open_dm(&cli, &bot, &me.pubkey)?,
        };
        guard(&shared.buzz_alerts).dm = Some((me.relay.clone(), me.pubkey.clone(), dm.clone()));
        buzz::send_message(&cli, &bot, &dm, text)
    })();
    {
        let mut state = guard(&shared.buzz_alerts);
        match &outcome {
            Ok(()) => {
                state.sent_at = Some(Clock::system().now);
                state.problem = None;
            }
            Err(problem) => {
                // The conversation may be gone; open it again next time.
                state.dm = None;
                state.problem = Some(problem.clone());
            }
        }
    }
    match &outcome {
        Ok(()) => store::log(&shared.dir, "buzz alert sent"),
        Err(problem) => store::log(&shared.dir, &format!("buzz alert not sent: {problem}")),
    }
    outcome
}

/// What the settings show about reminderbot, the Buzz identity for alerts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BuzzBotView {
    pubkey: String,
    npub: String,
}

/// reminderbot, the Buzz identity for alerts: made the first time it is asked for (the
/// secret goes to the keychain, the public key to the settings), the same one
/// after that.
#[tauri::command(async)]
fn buzz_bot_identity(app: AppHandle, shared: State<Shared>) -> Result<BuzzBotView, String> {
    let known = shared.lock().state.settings.buzz_bot_pubkey.clone();
    let pubkey = if !known.is_empty() && Keychain.has(secrets::BUZZ_BOT_KEY) {
        known
    } else {
        let key = buzz::new_bot_key()?;
        Keychain.write(secrets::BUZZ_BOT_KEY, &key.secret_hex)?;
        store::log(&shared.dir, "made reminderbot, the Buzz identity for alerts");
        let pubkey = key.pubkey_hex.clone();
        change(&app, &shared, |state, _, _| {
            state.settings.buzz_bot_pubkey = key.pubkey_hex.clone();
            Ok(())
        })?;
        *guard(&shared.buzz_alerts) = AlertState::default();
        pubkey
    };
    let npub = buzz::npub(&pubkey).ok_or("reminderbot's key could not be read.")?;
    Ok(BuzzBotView { pubkey, npub })
}

/// Sends a test alert now, so the setup can be checked.
#[tauri::command(async)]
fn buzz_test_alert(app: AppHandle, shared: State<Shared>) -> Result<(), String> {
    let outcome = send_buzz_alert(&shared, "🔔 A test alert from reminderbot. When a block of your day starts ringing, its alert arrives here like this.");
    let _ = app.emit("state-changed", ());
    outcome
}

/// Remembers which app the ring is about to interrupt.
fn note_interrupted_app(app: &AppHandle, shared: &Shared) {
    let mut interrupted = guard(&shared.interrupted_app);
    if interrupted.is_none() {
        *interrupted = helper::front_app_id().filter(|id| *id != app.config().identifier);
    }
}

/// Opens, updates or closes the ring window so that it shows `ring`.
fn sync_ring_window(app: &AppHandle, shared: &Shared, ring: Option<Ring>) {
    let existing = app.get_webview_window(RING_WINDOW);
    match (ring, existing) {
        (None, Some(window)) => {
            // If the ring still has the keyboard, give it back to the app it
            // interrupted, so that answering does not leave the user in PlanMinder.
            // If the user moved on to another app or into the planner, leave them there.
            let ring_has_keyboard = window.is_focused().unwrap_or(false);
            let _ = window.destroy();
            let interrupted = guard(&shared.interrupted_app).take();
            #[cfg(target_os = "macos")]
            if ring_has_keyboard {
                let planner_open = app
                    .get_webview_window(MAIN_WINDOW)
                    .and_then(|main| main.is_visible().ok())
                    .unwrap_or(false);
                if !planner_open {
                    let _ = app.hide();
                } else if let Some(bundle_id) = interrupted {
                    helper::activate_app(&bundle_id);
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (ring_has_keyboard, interrupted);
        }
        (None, None) => {}
        (Some(ring), Some(window)) => {
            let _ = window.emit("ring-changed", &ring);
            note_interrupted_app(app, shared);
            let _ = window.set_focus();
        }
        (Some(ring), None) => {
            note_interrupted_app(app, shared);
            let (width, height) = (440.0, 348.0);
            // A window that stays on top only while it rings. The close
            // button is off: a ring ends with an answer or by timing out.
            let mut builder =
                WebviewWindowBuilder::new(app, RING_WINDOW, WebviewUrl::App("ring.html".into()))
                    .title(APP_NAME)
                    .inner_size(width, height)
                    .resizable(false)
                    .maximizable(false)
                    .minimizable(false)
                    .closable(false)
                    .always_on_top(true)
                    .visible_on_all_workspaces(true)
                    .skip_taskbar(true)
                    // The first click on a ring must press its button even
                    // when PlanMinder is not the app in front.
                    .accept_first_mouse(true)
                    .focused(true);
            #[cfg(target_os = "macos")]
            {
                builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
            }
            if let Ok(Some(monitor)) = app.primary_monitor() {
                let scale = monitor.scale_factor();
                let size = monitor.size().to_logical::<f64>(scale);
                let origin = monitor.position().to_logical::<f64>(scale);
                builder = builder.position(origin.x + (size.width - width) / 2.0, origin.y + 72.0);
            }
            match builder.build() {
                // A new window of an app in the background does not get the
                // keyboard by itself; a ring asks for it.
                Ok(window) => {
                    let _ = window.set_focus();
                }
                Err(error) => {
                    // The window could not be shown: say it with a notification.
                    store::log(&shared.dir, &format!("could not open the ring window: {error}"));
                    notify(app, shared, &format!("{} {}", ring.emoji, ring.title), "It is time to start.");
                }
            }
        }
    }
}

fn start_scheduler(app: AppHandle, shared: Shared) {
    std::thread::spawn(move || {
        let mut ticks: u64 = 0;
        loop {
            // Shortly after the start, and then as often as the settings say.
            let every = u64::from(shared.lock().state.settings.sync_every_min) * 60;
            let last = *guard(&shared.last_sync_tick);
            if ticks >= 5 && last.is_none_or(|last| ticks >= last + every) {
                *guard(&shared.last_sync_tick) = Some(ticks);
                sync_in_background(&app, &shared);
            }
            // Travel times the plan needs: at the start, and again each hour
            // for places that could not be found earlier.
            if ticks % 3600 == 8 {
                look_up_travel_in_background(&app, &shared);
            }
            ticks += 1;
            tick_once(&app, &shared);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

/// One pass of the scheduler: let the engine decide, then carry it out.
fn tick_once(app: &AppHandle, shared: &Shared) {
    let clock = Clock::system();
    let effects = {
        let mut inner = shared.lock();
        let Inner { state, rt } = &mut *inner;
        engine::tick(state, rt, &clock)
    };
    carry_out(app, shared, effects);
}

/// Applies a change from a window, then lets the scheduler react to it at
/// once (a block dropped on the current time rings now) and saves.
fn change<T>(
    app: &AppHandle,
    shared: &Shared,
    apply: impl FnOnce(&mut AppState, &mut Runtime, &Clock) -> Result<T, String>,
) -> Result<T, String> {
    let clock = Clock::system();
    let (value, effects) = {
        let mut inner = shared.lock();
        let Inner { state, rt } = &mut *inner;
        let value = apply(state, rt, &clock)?;
        let mut effects = engine::tick(state, rt, &clock);
        if !effects.contains(&Effect::Save) {
            effects.push(Effect::Save);
        }
        (value, effects)
    };
    carry_out(app, shared, effects);
    look_up_travel_in_background(app, shared);
    Ok(value)
}

// ---------------------------------------------------------------------------
// Travel time
// ---------------------------------------------------------------------------

/// How many pairs of places are looked up in one go.
const LOOKUPS_AT_A_TIME: usize = 4;

/// Looks up the travel times the plan still needs, a few at a time, on
/// another thread. Each pair of places is asked about once and remembered.
/// The two place texts of a trip are sent to Apple's maps service; nothing is
/// looked up when that is switched off in the settings.
fn look_up_travel_in_background(app: &AppHandle, shared: &Shared) {
    let clock = Clock::system();
    let needed = {
        let inner = shared.lock();
        travel::lookups_needed(&inner.state, &clock.date, clock.now, LOOKUPS_AT_A_TIME)
    };
    if needed.is_empty() {
        return;
    }
    let (app, shared) = (app.clone(), shared.clone());
    std::thread::spawn(move || {
        let Ok(_busy) = shared.looking_up_travel.try_lock() else {
            return;
        };
        let (mode, home) = {
            let inner = shared.lock();
            (inner.state.settings.travel_mode, inner.state.settings.home.clone())
        };
        let mut found = 0;
        let mut asked = 0;
        for (from, to) in &needed {
            let now = Clock::system().now;
            match helper::travel_estimate(from, to, mode, Some(&home)) {
                Ok(mut estimate) => {
                    // A match on the other side of the world is a wrong match, not a trip.
                    if estimate.minutes.is_some_and(|m| m > model::MAX_TRAVEL_MINUTES) {
                        estimate.detail = format!("the best match is too far away to be a trip ({})", estimate.detail);
                        estimate.minutes = None;
                    }
                    asked += 1;
                    found += usize::from(estimate.minutes.is_some());
                    let mut inner = shared.lock();
                    travel::remember(&mut inner.state, from, to, mode, estimate.minutes, model::TravelSource::Maps, &estimate.detail, now);
                }
                Err(problem) => {
                    store::log(&shared.dir, &format!("travel times could not be looked up: {problem}"));
                    break;
                }
            }
        }
        drop(_busy);
        if asked > 0 {
            store::log(&shared.dir, &format!("travel times looked up for {asked} trips, {found} found"));
            carry_out(&app, &shared, vec![Effect::Save]);
            // There may be more than one batch.
            look_up_travel_in_background(&app, &shared);
        }
    });
}

/// The user's decision on travel time for one block: minutes to leave early,
/// 0 for "no travel needed", or nothing to go back to undecided. Works for
/// calendar blocks too: the travel time is the user's, not the calendar's.
#[tauri::command]
fn set_travel(app: AppHandle, shared: State<Shared>, block_id: String, minutes: Option<u32>) -> Result<(), String> {
    change(&app, &shared, |state, _, clock| travel::decide(state, &block_id, minutes, clock.now))
}

fn show_main(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[tauri::command]
fn get_state(shared: State<Shared>) -> AppView {
    static CONNECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !CONNECTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        store::log(&shared.dir, "planner window connected");
    }
    let clock = Clock::system();
    let google_secret = shared.has_google_secret();
    let signing_in = *guard(&shared.signing_in);
    let sign_in_error = guard(&shared.sign_in_error).clone();
    let syncing = shared.syncing.try_lock().is_err();
    let alerts = {
        let state = guard(&shared.buzz_alerts);
        AlertState { sent_at: state.sent_at, problem: state.problem.clone(), ..AlertState::default() }
    };
    let inner = shared.lock();
    let minute_now = clock.minute();
    let running = inner
        .state
        .blocks
        .iter()
        .filter(|b| b.date == clock.date && b.start_min <= minute_now && minute_now < b.end_min);
    let current_block_id = engine::current_block(running).map(|b| b.id.clone());
    let settings = &inner.state.settings;
    let paused = |until: Option<i64>| until.filter(|t| *t > clock.now);
    let paused_until = paused(inner.rt.paused_until);
    // Holidays only while the check is on, and only from calendars that are on.
    let ahead = if settings.calendar_sync && settings.holiday_check {
        guard(&shared.ahead).for_calendars(&inner.state.calendars)
    } else {
        calendars::Ahead::default()
    };
    let read_ahead = i64::from(settings.read_ahead_days());
    let look_ahead_until = local_place(clock.midnight + (read_ahead - 1) * 86_400 + 12 * 3600).0;
    AppView {
        activities: inner.state.activities.clone(),
        blocks: inner.state.blocks.clone(),
        settings: settings.clone(),
        calendars: inner.state.calendars.clone(),
        accounts: inner.state.accounts.clone(),
        legs: travel::legs(&inner.state, clock.now),
        holidays: ahead.holidays,
        meetings: ahead.meetings,
        look_ahead_until,
        holiday_calendars: inner.state.calendars.iter().filter(|c| c.holidays()).map(|c| c.key.clone()).collect(),
        runtime: RuntimeView {
            now: clock.now,
            today: clock.date.clone(),
            current_block_id,
            paused_until,
            quiet_now: settings.in_quiet_hours(minute_now),
            maps_supported: helper::supported(),
            buzz_cli: buzz::cli_path().is_some(),
            buzz_showing: inner
                .rt
                .buzz
                .published
                .as_ref()
                .filter(|s| s.until > clock.now)
                .map(|s| format!("{} {}", s.emoji, s.text).trim().to_string()),
            buzz_problem: inner.rt.buzz.problem.clone(),
            buzz_bot_npub: buzz::npub(&settings.buzz_bot_pubkey),
            buzz_alert_sent_at: alerts.sent_at,
            buzz_alert_problem: alerts.problem.clone(),
            signing_in,
            sign_in_error,
            syncing,
            google_secret,
        },
    }
}

// ---------------------------------------------------------------------------
// Calendars
// ---------------------------------------------------------------------------

/// Local date and minutes after midnight of an instant.
fn local_place(epoch: i64) -> (String, u32) {
    use chrono::{TimeZone, Timelike};
    match chrono::Local.timestamp_opt(epoch, 0).single() {
        Some(time) => (time.format("%Y-%m-%d").to_string(), time.hour() * 60 + time.minute()),
        None => (String::new(), 0),
    }
}

fn oauth_client(settings: &Settings, provider: Provider) -> oauth::Client {
    oauth::Client {
        provider,
        client_id: match provider {
            Provider::Google => settings.google_client_id.clone(),
            Provider::Microsoft => settings.microsoft_client_id.clone(),
        },
        tenant: settings.microsoft_tenant.clone(),
    }
}

/// Opens a sign-in page or a meeting link in the user's browser. Only https.
fn open_in_browser(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only https links are opened.".into());
    }
    #[cfg(target_os = "macos")]
    {
        let opened = std::process::Command::new("/usr/bin/open").arg(url).status().map(|s| s.success()).unwrap_or(false);
        if opened { Ok(()) } else { Err("The browser could not be opened.".into()) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Opening the browser is only set up for macOS so far.".into())
    }
}

/// An access token for `provider`: the one in memory while it lasts, else a
/// new one from the sign-in kept in the keychain.
fn access_token(shared: &Shared, provider: Provider) -> Result<String, oauth::TokenError> {
    if let Some((token, until)) = guard(&shared.access_tokens).get(&provider) {
        if Instant::now() < *until {
            return Ok(token.clone());
        }
    }
    let client = oauth_client(&shared.lock().state.settings, provider);
    let tokens = oauth::refresh(&client, &client.endpoints(), &oauth::Deps { transport: &Curl, secrets: &Keychain })?;
    remember_access_token(shared, provider, &tokens);
    Ok(tokens.access_token)
}

fn remember_access_token(shared: &Shared, provider: Provider, tokens: &oauth::Tokens) {
    // A minute less than its life, so it is never used at its last second.
    let life = Duration::from_secs(tokens.expires_in.clamp(120, 86_400) as u64 - 60);
    guard(&shared.access_tokens).insert(provider, (tokens.access_token.clone(), Instant::now() + life));
}

/// Reads one account's calendars and events and fills them into the timetable.
fn sync_provider(shared: &Shared, provider: Provider) -> Result<String, String> {
    let token = access_token(shared, provider).map_err(|e| e.message().to_string())?;
    let api = calendars::Api::default();
    let remote = calendars::list_calendars(&Curl, &api, provider, &token)?;

    let clock = Clock::system();
    let (today, minute) = (clock.date.clone(), clock.minute());
    let (sources, fill_days, read_ahead) = {
        let mut inner = shared.lock();
        calendars::apply_calendar_list(&mut inner.state, provider, &remote, &today, minute);
        let settings = &inner.state.settings;
        let (fill_days, read_ahead) = (i64::from(settings.fill_days), i64::from(settings.read_ahead_days()));
        let sources: Vec<CalendarSource> =
            inner.state.calendars.iter().filter(|c| c.provider == provider && c.enabled).cloned().collect();
        (sources, fill_days, read_ahead)
    };

    // Events are filled in for the days the settings say (two weeks unless
    // changed); holidays and meetings are read further ahead while the holiday
    // check is on, to find meetings on holidays in time.
    let fill_until = clock.midnight + fill_days * 86_400;
    let (from, to) = (clock.midnight, clock.midnight + read_ahead * 86_400);
    let mut fetched = Vec::new();
    let mut problems = Vec::new();
    let mut events_seen = 0;
    for source in &sources {
        match calendars::list_events(&Curl, &api, provider, &token, &source.calendar_id, from, to) {
            Ok(events) => {
                guard(&shared.ahead).update(source, &events, &local_place);
                // A holiday calendar's events never become blocks.
                let timed: Vec<calendars::RemoteEvent> = if source.holidays() {
                    Vec::new()
                } else {
                    events.timed.into_iter().filter(|e| e.start < fill_until).collect()
                };
                events_seen += timed.len();
                fetched.push((source.key.clone(), timed));
            }
            // This calendar's blocks stay as they are until it can be read again.
            Err(problem) => problems.push(format!("{}: {problem}", source.name)),
        }
    }

    let summary = {
        let mut inner = shared.lock();
        calendars::merge(&mut inner.state, &fetched, &calendars::Local { now: Clock::system().now, place: &local_place })
    };
    let ahead = guard(&shared.ahead).clone();
    let (holidays, meetings) = (
        ahead.holidays.iter().filter(|h| h.calendar.starts_with(provider.key())).count(),
        ahead.meetings.iter().filter(|m| m.calendar.starts_with(provider.key())).count(),
    );
    if !problems.is_empty() {
        return Err(problems.join(" "));
    }
    Ok(format!(
        "{} of {} calendars on, {events_seen} events in the next {} days; {} added, {} changed, {} removed; \
         {holidays} holiday days and {meetings} meetings in the next {} days",
        sources.len(),
        remote.len(),
        fill_days,
        summary.added,
        summary.changed,
        summary.removed,
        read_ahead
    ))
}

/// Syncs every connected account now, on the calling thread. Skipped if a
/// sync is already running.
fn sync_now(app: &AppHandle, shared: &Shared) {
    let Ok(_running) = shared.syncing.try_lock() else {
        return;
    };
    let (switched_on, connected) = {
        let inner = shared.lock();
        (inner.state.settings.calendar_sync, inner.state.accounts.iter().map(|a| a.provider).collect::<Vec<Provider>>())
    };
    if !switched_on || connected.is_empty() {
        return;
    }
    let _ = app.emit("state-changed", ());
    for provider in connected {
        let outcome = sync_provider(shared, provider);
        let now = Clock::system().now;
        {
            let mut inner = shared.lock();
            if let Some(account) = inner.state.accounts.iter_mut().find(|a| a.provider == provider) {
                match &outcome {
                    Ok(_) => {
                        account.last_sync_at = Some(now);
                        account.last_error = None;
                    }
                    Err(problem) => account.last_error = Some(problem.clone()),
                }
            }
        }
        match outcome {
            Ok(summary) => store::log(&shared.dir, &format!("calendar sync, {}: {summary}", provider.label())),
            Err(problem) => store::log(&shared.dir, &format!("calendar sync, {}, did not work: {problem}", provider.label())),
        }
    }
    drop(_running);
    // Save, refresh the planner, and let a block that is due ring at once.
    let clock = Clock::system();
    let mut effects = {
        let mut inner = shared.lock();
        let Inner { state, rt } = &mut *inner;
        engine::tick(state, rt, &clock)
    };
    if !effects.contains(&Effect::Save) {
        effects.push(Effect::Save);
    }
    carry_out(app, shared, effects);
    look_up_travel_in_background(app, shared);
}

fn sync_in_background(app: &AppHandle, shared: &Shared) {
    let (app, shared) = (app.clone(), shared.clone());
    std::thread::spawn(move || sync_now(&app, &shared));
}

/// Starts a sign-in: saves the registration IDs the user typed, opens the
/// provider's sign-in page in the browser, and waits for it on another thread.
#[tauri::command]
fn connect_account(
    app: AppHandle,
    shared: State<Shared>,
    provider: Provider,
    client_id: String,
    tenant: Option<String>,
) -> Result<(), String> {
    {
        let mut waiting = guard(&shared.signing_in);
        if let Some(other) = *waiting {
            return Err(format!("A {} sign-in is already waiting in the browser.", other.label()));
        }
        *waiting = Some(provider);
    }
    *guard(&shared.sign_in_error) = None;
    let client = change(&app, &shared, |state, _, _| {
        let mut settings = state.settings.clone();
        match provider {
            Provider::Google => settings.google_client_id = client_id,
            Provider::Microsoft => {
                settings.microsoft_client_id = client_id;
                settings.microsoft_tenant = tenant.unwrap_or_default();
            }
        }
        state.settings = settings.normalized();
        Ok(oauth_client(&state.settings, provider))
    });
    let client = match client {
        Ok(client) => client,
        Err(error) => {
            *guard(&shared.signing_in) = None;
            return Err(error);
        }
    };

    let shared = shared.inner().clone();
    std::thread::spawn(move || {
        store::log(&shared.dir, &format!("sign-in to {} started in the browser", provider.label()));
        let deps = oauth::Deps { transport: &Curl, secrets: &Keychain };
        let outcome = oauth::sign_in(&client, &client.endpoints(), &deps, &open_in_browser, SIGN_IN_TIMEOUT);
        *guard(&shared.signing_in) = None;
        match outcome {
            Ok(tokens) => {
                remember_access_token(&shared, provider, &tokens);
                let now = Clock::system().now;
                {
                    let mut inner = shared.lock();
                    inner.state.accounts.retain(|a| a.provider != provider);
                    inner.state.accounts.push(Account {
                        provider,
                        email: tokens.email.clone().unwrap_or_default(),
                        connected_at: now,
                        last_sync_at: None,
                        last_error: None,
                    });
                }
                store::log(&shared.dir, &format!("{} is connected", provider.label()));
                sync_now(&app, &shared);
            }
            Err(problem) => {
                store::log(&shared.dir, &format!("sign-in to {} did not work: {problem}", provider.label()));
                *guard(&shared.sign_in_error) = Some((provider, problem));
            }
        }
        let _ = app.emit("state-changed", ());
    });
    Ok(())
}

/// Forgets an account here: its sign-in is removed from the keychain, and its
/// calendars and upcoming blocks from the plan. (The permission given to the
/// app registration stays with the provider until the user removes it there.)
#[tauri::command]
fn disconnect_account(app: AppHandle, shared: State<Shared>, provider: Provider) -> Result<(), String> {
    Keychain.delete(oauth::refresh_token_item(provider));
    guard(&shared.access_tokens).remove(&provider);
    store::log(&shared.dir, &format!("{} was disconnected", provider.label()));
    change(&app, &shared, |state, _, clock| {
        calendars::forget_account(state, provider, &clock.date, clock.minute());
        Ok(())
    })
}

/// Changes how one calendar is filled in, then reads the calendars again.
#[tauri::command]
fn save_calendar(app: AppHandle, shared: State<Shared>, key: String, enabled: bool, ring: bool) -> Result<(), String> {
    change(&app, &shared, |state, _, clock| {
        let calendar = state.calendars.iter_mut().find(|c| c.key == key).ok_or("That calendar is no longer listed.")?;
        calendar.enabled = enabled;
        calendar.ring = ring;
        if !enabled {
            calendars::drop_upcoming(state, &key, &clock.date, clock.minute());
        }
        Ok(())
    })?;
    sync_in_background(&app, &shared);
    Ok(())
}

#[tauri::command]
fn sync_calendars(app: AppHandle, shared: State<Shared>) {
    sync_in_background(&app, &shared);
}

/// Opens a calendar block's meeting link in the browser. Only ever called
/// from a click on a button that names the site.
#[tauri::command(async)]
fn open_join(shared: State<Shared>, block_id: String) -> Result<(), String> {
    let link = shared
        .lock()
        .state
        .blocks
        .iter()
        .find(|b| b.id == block_id)
        .and_then(|b| b.join_url.clone())
        .ok_or("This block has no meeting link.")?;
    let host = engine::link_host(Some(&link)).ok_or("This block's meeting link is not an https link.")?;
    store::log(&shared.dir, &format!("opened the meeting link ({host})"));
    open_in_browser(&link)
}

/// Opens a meeting on its calendar's web page, where it can be moved. Only
/// the link the calendar gave is opened, never one sent from the planner.
#[tauri::command(async)]
fn open_event(shared: State<Shared>, calendar: String, event_id: String) -> Result<(), String> {
    let link = guard(&shared.ahead)
        .meetings
        .iter()
        .find(|m| m.calendar == calendar && m.event_id == event_id)
        .and_then(|m| m.link.clone())
        .ok_or("This meeting has no link to its calendar. Open it in your calendar app.")?;
    let host = engine::link_host(Some(&link)).ok_or("This meeting's link is not an https link.")?;
    store::log(&shared.dir, &format!("opened a meeting on a holiday in its calendar ({host})"));
    open_in_browser(&link)
}

/// Stops pointing out a meeting on a holiday: the user keeps it where it is.
#[tauri::command]
fn keep_on_holiday(app: AppHandle, shared: State<Shared>, calendar: String, event_id: String) -> Result<(), String> {
    change(&app, &shared, |state, _, _| {
        let mut settings = state.settings.clone();
        settings.kept_on_holidays.push(format!("{calendar}|{event_id}"));
        state.settings = settings.normalized();
        Ok(())
    })
}

#[tauri::command]
fn save_activity(app: AppHandle, shared: State<Shared>, activity: Activity) -> Result<(), String> {
    change(&app, &shared, |state, _, _| state.upsert_activity(activity))
}

#[tauri::command]
fn delete_activity(app: AppHandle, shared: State<Shared>, id: String) -> Result<(), String> {
    change(&app, &shared, |state, _, _| {
        state.delete_activity(&id);
        Ok(())
    })
}

#[tauri::command]
fn save_block(app: AppHandle, shared: State<Shared>, block: Block) -> Result<(), String> {
    change(&app, &shared, |state, _, _| state.upsert_block(block))
}

#[tauri::command]
fn delete_block(app: AppHandle, shared: State<Shared>, id: String) -> Result<(), String> {
    change(&app, &shared, |state, _, _| {
        state.delete_block(&id);
        Ok(())
    })
}

#[tauri::command]
fn block_action(app: AppHandle, shared: State<Shared>, id: String, action: BlockAction) -> Result<(), String> {
    change(&app, &shared, |state, _, _| engine::block_action(state, &id, action))
}

#[tauri::command]
fn save_settings(app: AppHandle, shared: State<Shared>, settings: Settings) -> Result<(), String> {
    let settings = settings.normalized();
    let read_again = change(&app, &shared, |state, _, clock| {
        let before = state.settings.clone();
        if before.calendar_sync && !settings.calendar_sync {
            // Calendars switched off: their meetings that are still to come go,
            // so that they do not ring from a copy that is no longer kept up.
            let keys: Vec<String> = state.calendars.iter().map(|c| c.key.clone()).collect();
            for key in keys {
                calendars::drop_upcoming(state, &key, &clock.date, clock.minute());
            }
        }
        let read_again = settings.calendar_sync
            && (!before.calendar_sync
                || before.fill_days != settings.fill_days
                || before.read_ahead_days() != settings.read_ahead_days());
        state.settings = settings;
        Ok(read_again)
    })?;
    if read_again {
        sync_in_background(&app, &shared);
    }
    Ok(())
}

/// The first run's choice: the starter items picked (possibly none). After
/// this the choice is not offered again.
#[tauri::command]
fn finish_setup(app: AppHandle, shared: State<Shared>, activities: Vec<Activity>) -> Result<(), String> {
    change(&app, &shared, |state, _, _| {
        let mut next = state.clone();
        for activity in activities {
            next.upsert_activity(activity)?;
        }
        next.settings.set_up = true;
        *state = next;
        Ok(())
    })
}

#[tauri::command]
fn get_ring(shared: State<Shared>) -> Option<Ring> {
    shared.lock().rt.ring.clone()
}

#[tauri::command]
fn ring_response(app: AppHandle, shared: State<Shared>, ring_id: u64, response: Response) -> Result<(), String> {
    store::log(&shared.dir, &format!("ring answer: {response:?}"));
    let clock = Clock::system();
    let effects = {
        let mut inner = shared.lock();
        let Inner { state, rt } = &mut *inner;
        engine::respond(state, rt, &clock, ring_id, response)
    };
    carry_out(&app, &shared, effects);
    Ok(())
}

#[tauri::command]
fn test_ring(app: AppHandle, shared: State<Shared>) {
    let clock = Clock::system();
    let effects = {
        let mut inner = shared.lock();
        let Inner { state, rt } = &mut *inner;
        engine::test_ring(state, rt, &clock)
    };
    carry_out(&app, &shared, effects);
}

fn pause(app: &AppHandle, shared: &Shared, minutes: u32) {
    store::log(&shared.dir, &if minutes == 0 { "resumed".to_string() } else { format!("paused for {minutes} minutes") });
    let clock = Clock::system();
    let effects = {
        let mut inner = shared.lock();
        let Inner { state, rt } = &mut *inner;
        engine::pause_all(rt, &clock, minutes);
        engine::tick(state, rt, &clock)
    };
    carry_out(app, shared, effects);
    let _ = app.emit("state-changed", ());
}

/// The pause switch: no rings for `minutes`; 0 resumes.
#[tauri::command]
fn pause_all(app: AppHandle, shared: State<Shared>, minutes: u32) {
    pause(&app, &shared, minutes);
}

/// The ring window calls this if the web view refuses to play its own sound.
#[tauri::command(async)]
fn beep() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("/usr/bin/afplay")
            .arg("/System/Library/Sounds/Glass.aiff")
            .spawn();
    }
}

/// The ring window reports that it is showing and whether its sound started.
#[tauri::command]
fn ring_ready(shared: State<Shared>, sound: String) {
    let sound: String = sound.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    store::log(&shared.dir, &format!("ring window showing (sound: {sound})"));
}

#[tauri::command]
fn show_planner(app: AppHandle) {
    show_main(&app);
}

/// The home folder and executable that opening at login works from.
fn login_paths() -> Result<(PathBuf, PathBuf), String> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).ok_or("The home folder is not known.")?;
    let exe = std::env::current_exe().map_err(|e| format!("Could not find PlanMinder's own program: {e}"))?;
    Ok((PathBuf::from(home), exe))
}

/// Whether PlanMinder opens when the user logs in.
#[tauri::command]
fn get_login_item(app: AppHandle) -> Result<login::LoginItem, String> {
    let (home, exe) = login_paths()?;
    Ok(login::status(&home, &app.config().identifier, &exe))
}

/// Switches opening at login on or off.
#[tauri::command]
fn set_login_item(app: AppHandle, shared: State<Shared>, on: bool) -> Result<login::LoginItem, String> {
    let (home, exe) = login_paths()?;
    let item = login::set(&home, &app.config().identifier, &exe, on)?;
    store::log(&shared.dir, &format!("open at login switched {}", if item.on { "on" } else { "off" }));
    Ok(item)
}

fn data_dir(app: &tauri::App) -> PathBuf {
    // PLANMINDER_DATA_DIR keeps a second copy (a test run) away from the real plan.
    if let Some(dir) = std::env::var_os("PLANMINDER_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("planminder"))
}

fn build_tray(app: &tauri::App, shared: Shared) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open PlanMinder", true, None::<&str>)?;
    let pause_30 = MenuItem::with_id(app, "pause-30", "Pause rings for 30 minutes", true, None::<&str>)?;
    let pause_60 = MenuItem::with_id(app, "pause-60", "Pause rings for 1 hour", true, None::<&str>)?;
    let resume = MenuItem::with_id(app, "pause-0", "Resume", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit PlanMinder", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &pause_30, &pause_60, &resume, &quit])?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::with_id("planminder")
        .icon(icon)
        .icon_as_template(true)
        .tooltip(APP_NAME)
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            id => {
                if let Some(minutes) = id.strip_prefix("pause-").and_then(|m| m.parse::<u32>().ok()) {
                    pause(app, &shared, minutes);
                }
            }
        })
        .build(app)?;
    Ok(())
}

fn main() {
    let mut builder = tauri::Builder::default();
    // One PlanMinder per plan. A run with its own data folder (a test run) is
    // a separate plan, so it may run beside the real one.
    if std::env::var_os("PLANMINDER_DATA_DIR").filter(|d| !d.is_empty()).is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)));
    }
    let app = builder
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let dir = data_dir(app);
            let (store, state) = store::open(&dir);
            store::log(&dir, &format!("started; data in {}", dir.display()));
            let shared = Shared {
                inner: Arc::new(Mutex::new(Inner { state, rt: Runtime::default() })),
                store: Arc::new(Mutex::new(store)),
                dir: Arc::new(dir),
                interrupted_app: Arc::new(Mutex::new(None)),
                last_sync_tick: Arc::new(Mutex::new(None)),
                access_tokens: Arc::new(Mutex::new(HashMap::new())),
                signing_in: Arc::new(Mutex::new(None)),
                sign_in_error: Arc::new(Mutex::new(None)),
                syncing: Arc::new(Mutex::new(())),
                looking_up_travel: Arc::new(Mutex::new(())),
                google_secret_seen: Arc::new(Mutex::new(None)),
                ahead: Arc::new(Mutex::new(calendars::Ahead::default())),
                buzz_alerts: Arc::new(Mutex::new(AlertState::default())),
            };
            app.manage(shared.clone());
            build_tray(app, shared.clone())?;
            start_scheduler(app.handle().clone(), shared);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the planner hides it; the app keeps running so that it can ring.
            if window.label() == MAIN_WINDOW {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_activity,
            delete_activity,
            save_block,
            delete_block,
            block_action,
            save_settings,
            get_ring,
            ring_response,
            test_ring,
            pause_all,
            finish_setup,
            beep,
            ring_ready,
            show_planner,
            get_login_item,
            set_login_item,
            connect_account,
            disconnect_account,
            save_calendar,
            sync_calendars,
            open_join,
            open_event,
            keep_on_holiday,
            buzz_bot_identity,
            buzz_test_alert,
            set_travel,
        ])
        .build(tauri::generate_context!())
        .expect("PlanMinder could not start");

    app.run(|_handle, _event| {
        // Clicking the Dock icon brings the planner back.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            show_main(_handle);
        }
    });
}
