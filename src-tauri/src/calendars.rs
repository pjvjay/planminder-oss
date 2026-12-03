//! Reads calendars and events from Google Calendar and Microsoft 365, and
//! fills them into the timetable as blocks.
//!
//! Three parts:
//! * [`list_calendars`] and [`list_events`] ask a provider and turn its
//!   answer into the same plain shape for both.
//! * [`apply_calendar_list`] keeps the stored list of calendars in step.
//! * [`merge`] turns events into blocks: new events appear, changed ones
//!   follow, and events that are gone from the calendar are removed if they
//!   have not started yet. Nothing here talks to the network or the clock.
//!
//! Only read access is used. Event descriptions are never requested.

use crate::http::Transport;
use crate::model::{is_holiday_calendar, AppState, Block, CalendarSource, Provider, Status};
use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use url::Url;

/// An all-day event longer than this is not taken for a holiday.
const LONGEST_HOLIDAY_DAYS: i64 = 4;
/// A stop for paging, far above what a real calendar has in the days read.
const MAX_PAGES: usize = 20;
/// The symbol a calendar block gets in the timetable.
const CALENDAR_EMOJI: &str = "📅";

/// Where the two services are. Tests point these at a stand-in.
#[derive(Clone, Debug, PartialEq)]
pub struct Api {
    pub google: String,
    pub graph: String,
}

impl Default for Api {
    fn default() -> Self {
        Api { google: "https://www.googleapis.com/calendar/v3".into(), graph: "https://graph.microsoft.com/v1.0".into() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteCalendar {
    pub id: String,
    pub name: String,
    /// `#rrggbb`, or empty if the service gave none.
    pub color: String,
    /// The account's main calendar.
    pub primary: bool,
}

/// A timed event the user is taking part in. All-day, cancelled and declined
/// events never become one of these.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteEvent {
    pub id: String,
    pub title: String,
    /// Epoch seconds.
    pub start: i64,
    pub end: i64,
    pub join_url: Option<String>,
    /// The event's location as the calendar has it: an address, a room, or
    /// the name of an online meeting. Empty if none.
    pub location: String,
    /// The event on the calendar's own web page, where it can be moved.
    pub link: Option<String>,
    /// Who organizes it, when that is someone else than the user.
    pub organizer: Option<String>,
}

/// An all-day event, such as a public holiday.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteDay {
    pub id: String,
    pub title: String,
    /// The first day, `YYYY-MM-DD`.
    pub first: String,
    /// The day after the last one, as both services give it.
    pub until: String,
    /// Marked as a holiday in the calendar itself: Outlook puts the holidays
    /// it adds to a calendar in the "Holiday" category.
    pub holiday: bool,
}

/// What one calendar has in a span of time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Events {
    pub timed: Vec<RemoteEvent>,
    pub days: Vec<RemoteDay>,
}

enum Item {
    Timed(RemoteEvent),
    Day(RemoteDay),
}

fn bearer(token: &str) -> (&'static str, String) {
    ("authorization", format!("Bearer {token}"))
}

fn rfc3339(epoch: i64) -> String {
    Utc.timestamp_opt(epoch, 0).single().unwrap_or_default().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn failure(provider: Provider, what: &str, status: u16, body: &Value) -> String {
    let detail = body["error"]["message"].as_str().unwrap_or("").lines().next().unwrap_or("");
    let detail: String = detail.chars().take(160).collect();
    let hint = match status {
        401 => " The sign-in was not accepted.",
        403 => " Access was refused: check that calendar read access was granted.",
        429 => " Too many requests; it will be tried again later.",
        _ => "",
    };
    format!("{} could not give {what} (error {status}).{hint} {detail}", provider.label()).trim().to_string()
}

/// An `https://` link, or nothing. Calendar text is not trusted to be a link.
fn https_link(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    let url = Url::parse(text).ok()?;
    (url.scheme() == "https" && url.host_str().is_some() && !text.contains(char::is_whitespace)).then(|| text.to_string())
}

fn color(value: &Value) -> String {
    let text = value.as_str().unwrap_or("").trim();
    let ok = text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit());
    if ok { text.to_lowercase() } else { String::new() }
}

/// A path segment added to a base address, escaped as needed.
fn with_segments(base: &str, segments: &[&str]) -> Result<Url, String> {
    let mut url = Url::parse(base).map_err(|_| "the calendar service's address is not valid".to_string())?;
    url.path_segments_mut().map_err(|_| "the calendar service's address is not valid".to_string())?.extend(segments);
    Ok(url)
}

/// The calendars of the signed-in account.
pub fn list_calendars(transport: &dyn Transport, api: &Api, provider: Provider, token: &str) -> Result<Vec<RemoteCalendar>, String> {
    let mut calendars = Vec::new();
    match provider {
        Provider::Google => {
            let mut page_token: Option<String> = None;
            for _ in 0..MAX_PAGES {
                let mut url = with_segments(&api.google, &["users", "me", "calendarList"])?;
                url.query_pairs_mut().append_pair("maxResults", "250");
                if let Some(token) = &page_token {
                    url.query_pairs_mut().append_pair("pageToken", token);
                }
                let reply = transport.get(url.as_str(), &[bearer(token)])?;
                let body = reply.json();
                if !reply.ok() {
                    return Err(failure(provider, "the list of calendars", reply.status, &body));
                }
                for item in body["items"].as_array().into_iter().flatten() {
                    let Some(id) = item["id"].as_str().filter(|id| !id.is_empty()) else {
                        continue;
                    };
                    // The user's own name for a calendar wins over the owner's.
                    let name = item["summaryOverride"].as_str().or(item["summary"].as_str()).unwrap_or(id);
                    calendars.push(RemoteCalendar {
                        id: id.to_string(),
                        name: name.to_string(),
                        color: color(&item["backgroundColor"]),
                        primary: item["primary"].as_bool().unwrap_or(false),
                    });
                }
                page_token = body["nextPageToken"].as_str().filter(|t| !t.is_empty()).map(str::to_string);
                if page_token.is_none() {
                    break;
                }
            }
        }
        Provider::Microsoft => {
            let mut url = with_segments(&api.graph, &["me", "calendars"])?;
            url.query_pairs_mut().append_pair("$select", "id,name,hexColor,isDefaultCalendar").append_pair("$top", "100");
            let mut next = Some(url.to_string());
            for _ in 0..MAX_PAGES {
                let Some(address) = next.take() else {
                    break;
                };
                let reply = transport.get(&address, &[bearer(token)])?;
                let body = reply.json();
                if !reply.ok() {
                    return Err(failure(provider, "the list of calendars", reply.status, &body));
                }
                for item in body["value"].as_array().into_iter().flatten() {
                    let Some(id) = item["id"].as_str().filter(|id| !id.is_empty()) else {
                        continue;
                    };
                    calendars.push(RemoteCalendar {
                        id: id.to_string(),
                        name: item["name"].as_str().unwrap_or("Calendar").to_string(),
                        color: color(&item["hexColor"]),
                        primary: item["isDefaultCalendar"].as_bool().unwrap_or(false),
                    });
                }
                next = next_link(&body, &api.graph);
            }
        }
    }
    Ok(calendars)
}

/// The next page's address, only if it is on the service the token is for.
fn next_link(body: &Value, base: &str) -> Option<String> {
    let link = body["@odata.nextLink"].as_str()?;
    let (link_url, base_url) = (Url::parse(link).ok()?, Url::parse(base).ok()?);
    (link_url.scheme() == base_url.scheme() && link_url.host_str() == base_url.host_str() && link_url.port() == base_url.port())
        .then(|| link.to_string())
}

/// The events of one calendar that overlap `from..to` (epoch seconds).
pub fn list_events(
    transport: &dyn Transport,
    api: &Api,
    provider: Provider,
    token: &str,
    calendar_id: &str,
    from: i64,
    to: i64,
) -> Result<Events, String> {
    let mut items: Vec<Item> = Vec::new();
    match provider {
        Provider::Google => {
            let mut page_token: Option<String> = None;
            for _ in 0..MAX_PAGES {
                let mut url = with_segments(&api.google, &["calendars", calendar_id, "events"])?;
                url.query_pairs_mut()
                    .append_pair("timeMin", &rfc3339(from))
                    .append_pair("timeMax", &rfc3339(to))
                    // Repeating events come as their single occurrences.
                    .append_pair("singleEvents", "true")
                    .append_pair("orderBy", "startTime")
                    .append_pair("maxResults", "250");
                if let Some(token) = &page_token {
                    url.query_pairs_mut().append_pair("pageToken", token);
                }
                let reply = transport.get(url.as_str(), &[bearer(token)])?;
                let body = reply.json();
                if !reply.ok() {
                    return Err(failure(provider, "the events", reply.status, &body));
                }
                items.extend(body["items"].as_array().into_iter().flatten().filter_map(google_item));
                page_token = body["nextPageToken"].as_str().filter(|t| !t.is_empty()).map(str::to_string);
                if page_token.is_none() {
                    break;
                }
            }
        }
        Provider::Microsoft => {
            let mut url = with_segments(&api.graph, &["me", "calendars", calendar_id, "calendarView"])?;
            url.query_pairs_mut()
                .append_pair("startDateTime", &rfc3339(from))
                .append_pair("endDateTime", &rfc3339(to))
                .append_pair(
                    "$select",
                    "id,subject,start,end,isAllDay,isCancelled,showAs,responseStatus,onlineMeeting,onlineMeetingUrl,location,\
                     categories,webLink,isOrganizer,organizer",
                )
                .append_pair("$top", "200");
            let headers = [bearer(token), ("prefer", "outlook.timezone=\"UTC\"".to_string())];
            let mut next = Some(url.to_string());
            for _ in 0..MAX_PAGES {
                let Some(address) = next.take() else {
                    break;
                };
                let reply = transport.get(&address, &headers)?;
                let body = reply.json();
                if !reply.ok() {
                    return Err(failure(provider, "the events", reply.status, &body));
                }
                items.extend(body["value"].as_array().into_iter().flatten().filter_map(graph_item));
                next = next_link(&body, &api.graph);
            }
        }
    }
    let mut events = Events::default();
    for item in items {
        match item {
            Item::Timed(event) => events.timed.push(event),
            Item::Day(day) => events.days.push(day),
        }
    }
    events.timed.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    events.days.sort_by(|a, b| (&a.first, &a.id).cmp(&(&b.first, &b.id)));
    Ok(events)
}

/// A person's name as the calendar gives it, or else their address.
fn person(name: &Value, address: &Value) -> Option<String> {
    [name, address].into_iter().find_map(|value| {
        let text: String = value.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(120).collect();
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    })
}

/// An all-day event from its first day and the day after its last.
fn all_day(id: &str, title_value: &Value, first: &str, until: &str, holiday: bool) -> Option<RemoteDay> {
    let parse = |text: &str| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
    (parse(first)? < parse(until)?).then(|| RemoteDay {
        id: id.to_string(),
        title: title(title_value),
        first: first.to_string(),
        until: until.to_string(),
        holiday,
    })
}

fn title(value: &Value) -> String {
    let text: String = value.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect();
    let text = text.trim();
    if text.is_empty() { "(No title)".to_string() } else { text.to_string() }
}

fn location(value: &Value) -> String {
    crate::model::clean_location(value.as_str().unwrap_or(""))
}

fn google_item(item: &Value) -> Option<Item> {
    let id = item["id"].as_str().filter(|id| !id.is_empty())?;
    if item["status"] == "cancelled" {
        return None;
    }
    // Markers, not appointments.
    if matches!(item["eventType"].as_str(), Some("workingLocation" | "birthday" | "outOfOffice")) {
        return None;
    }
    let declined = item["attendees"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|a| a["self"] == true && a["responseStatus"] == "declined");
    if declined {
        return None;
    }
    // An all-day event has `date` instead of `dateTime`.
    if let (Some(first), Some(until)) = (item["start"]["date"].as_str(), item["end"]["date"].as_str()) {
        return all_day(id, &item["summary"], first, until, false).map(Item::Day);
    }
    let start = DateTime::parse_from_rfc3339(item["start"]["dateTime"].as_str()?).ok()?.timestamp();
    let end = DateTime::parse_from_rfc3339(item["end"]["dateTime"].as_str()?).ok()?.timestamp();
    let video = item["conferenceData"]["entryPoints"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["entryPointType"] == "video")
        .and_then(|e| https_link(&e["uri"]));
    let join_url = https_link(&item["hangoutLink"]).or(video).or_else(|| https_link(&item["location"]));
    let organizer = &item["organizer"];
    (end > start).then(|| {
        Item::Timed(RemoteEvent {
            id: id.to_string(),
            title: title(&item["summary"]),
            start,
            end,
            join_url,
            location: location(&item["location"]),
            link: https_link(&item["htmlLink"]),
            organizer: if organizer["self"] == true { None } else { person(&organizer["displayName"], &organizer["email"]) },
        })
    })
}

/// Graph gives `2026-11-24T09:00:00.0000000` with the zone named beside it.
/// UTC is asked for, so anything else is not understood and is left out.
fn graph_time(value: &Value) -> Option<i64> {
    if !value["timeZone"].as_str().is_some_and(|zone| zone.eq_ignore_ascii_case("UTC")) {
        return None;
    }
    let naive = NaiveDateTime::parse_from_str(value["dateTime"].as_str()?, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Some(Utc.from_utc_datetime(&naive).timestamp())
}

fn graph_item(item: &Value) -> Option<Item> {
    let id = item["id"].as_str().filter(|id| !id.is_empty())?;
    if item["isCancelled"] == true || item["responseStatus"]["response"] == "declined" {
        return None;
    }
    if item["isAllDay"] == true {
        // All-day times are midnights that name the days, whatever zone is asked for.
        let first = item["start"]["dateTime"].as_str()?.get(..10)?;
        let until = item["end"]["dateTime"].as_str()?.get(..10)?;
        let holiday = item["categories"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|c| c.as_str().is_some_and(|c| matches!(c.trim().to_lowercase().as_str(), "holiday" | "holidays")));
        return all_day(id, &item["subject"], first, until, holiday).map(Item::Day);
    }
    // Markers, not appointments.
    if matches!(item["showAs"].as_str(), Some("oof" | "workingElsewhere")) {
        return None;
    }
    let start = graph_time(&item["start"])?;
    let end = graph_time(&item["end"])?;
    let join_url = https_link(&item["onlineMeeting"]["joinUrl"])
        .or_else(|| https_link(&item["onlineMeetingUrl"]))
        .or_else(|| https_link(&item["location"]["displayName"]));
    let organizer = &item["organizer"]["emailAddress"];
    (end > start).then(|| {
        Item::Timed(RemoteEvent {
            id: id.to_string(),
            title: title(&item["subject"]),
            start,
            end,
            join_url,
            location: location(&item["location"]["displayName"]),
            link: https_link(&item["webLink"]),
            organizer: if item["isOrganizer"] == true { None } else { person(&organizer["name"], &organizer["address"]) },
        })
    })
}

/// Brings the stored calendars of `provider` in step with what the service
/// lists. A new calendar is switched on only if it is the account's main one.
/// A calendar that is gone is forgotten, with its blocks that have not started.
///
/// The list is asked for while the timetable is free to change. If the
/// account was disconnected in the meantime, the list is not taken: it would
/// list that account's calendars again, and the read would fill them in.
pub fn apply_calendar_list(state: &mut AppState, provider: Provider, remote: &[RemoteCalendar], now_date: &str, now_min: u32) {
    if !state.accounts.iter().any(|a| a.provider == provider) {
        return;
    }
    let gone: Vec<String> = state
        .calendars
        .iter()
        .filter(|c| c.provider == provider && !remote.iter().any(|r| r.id == c.calendar_id))
        .map(|c| c.key.clone())
        .collect();
    for key in &gone {
        drop_upcoming(state, key, now_date, now_min);
    }
    state.calendars.retain(|c| !gone.contains(&c.key));

    for calendar in remote {
        let key = CalendarSource::key_for(provider, &calendar.id);
        let color = if calendar.color.is_empty() { default_color(provider) } else { calendar.color.clone() };
        match state.calendars.iter_mut().find(|c| c.key == key) {
            Some(known) => {
                known.name = calendar.name.clone();
                known.color = color;
            }
            None => state.calendars.push(CalendarSource {
                key,
                provider,
                calendar_id: calendar.id.clone(),
                name: calendar.name.clone(),
                color,
                // A holiday calendar is on from the start: it only points out meetings on its days.
                enabled: calendar.primary || is_holiday_calendar(provider, &calendar.id, &calendar.name),
                ring: true,
            }),
        }
    }
}

fn default_color(provider: Provider) -> String {
    match provider {
        Provider::Google => "#4285f4".into(),
        Provider::Microsoft => "#0078d4".into(),
    }
}

/// A block that has not begun: its start is still to come and it has not
/// been started early (as "Leaving now" does) or marked done. A skipped one
/// counts, and so does one whose rings went unanswered before its start: a
/// calendar block is never deleted by hand, only marked skipped, so one left
/// behind by its event or calendar could not be removed, and "Back to
/// planned" would make it ring for a meeting that is no longer there.
fn upcoming(block: &Block, now_date: &str, now_min: u32) -> bool {
    !matches!(block.status, Status::Active | Status::Done) && (block.date.as_str(), block.start_min) > (now_date, now_min)
}

/// Removes the blocks of calendar `key` that have not started. What already
/// happened stays in the timetable as it was.
pub fn drop_upcoming(state: &mut AppState, key: &str, now_date: &str, now_min: u32) -> usize {
    let before = state.blocks.len();
    state.blocks.retain(|b| !(b.source_calendar.as_deref() == Some(key) && upcoming(b, now_date, now_min)));
    before - state.blocks.len()
}

/// Forgets an account: its calendars and their blocks that have not started.
pub fn forget_account(state: &mut AppState, provider: Provider, now_date: &str, now_min: u32) {
    let keys: Vec<String> = state.calendars.iter().filter(|c| c.provider == provider).map(|c| c.key.clone()).collect();
    for key in &keys {
        drop_upcoming(state, key, now_date, now_min);
    }
    state.calendars.retain(|c| c.provider != provider);
    state.accounts.retain(|a| a.provider != provider);
}

/// One day of a public holiday.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Holiday {
    /// The key of the calendar it came from.
    pub calendar: String,
    pub date: String,
    pub name: String,
}

/// A timed event in the coming weeks, to be checked against holidays.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    pub calendar: String,
    pub event_id: String,
    pub title: String,
    pub date: String,
    pub start_min: u32,
    pub end_min: u32,
    /// The event on the calendar's web page, where it can be moved.
    pub link: Option<String>,
    /// Someone else who organizes it, who would have to move it.
    pub organizer: Option<String>,
}

/// The holidays and meetings of the days read ahead (Settings → Holidays), as the last
/// sync of each calendar found them. Kept in memory only: they are read
/// again at every sync.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ahead {
    pub holidays: Vec<Holiday>,
    pub meetings: Vec<Meeting>,
}

impl Ahead {
    /// Replaces what is known about `source` with what was just read from it.
    /// A holiday calendar gives holidays only; another calendar gives its
    /// meetings, and its all-day events marked as holidays.
    pub fn update(&mut self, source: &CalendarSource, events: &Events, place: &dyn Fn(i64) -> (String, u32)) {
        self.holidays.retain(|h| h.calendar != source.key);
        self.meetings.retain(|m| m.calendar != source.key);
        let holiday_calendar = source.holidays();
        for day in events.days.iter().filter(|d| holiday_calendar || d.holiday) {
            let (Ok(first), Ok(until)) =
                (NaiveDate::parse_from_str(&day.first, "%Y-%m-%d"), NaiveDate::parse_from_str(&day.until, "%Y-%m-%d"))
            else {
                continue;
            };
            let length = (until - first).num_days();
            if !(1..=LONGEST_HOLIDAY_DAYS).contains(&length) {
                continue;
            }
            for date in first.iter_days().take(length as usize) {
                self.holidays.push(Holiday { calendar: source.key.clone(), date: date.format("%Y-%m-%d").to_string(), name: day.title.clone() });
            }
        }
        if holiday_calendar {
            return;
        }
        for event in &events.timed {
            let (date, start_min) = place(event.start);
            let (end_date, end_min) = place(event.end);
            let end_min = if end_date == date { end_min } else { 24 * 60 };
            if date.is_empty() || end_min <= start_min {
                continue;
            }
            self.meetings.push(Meeting {
                calendar: source.key.clone(),
                event_id: event.id.clone(),
                title: event.title.clone(),
                date,
                start_min,
                end_min,
                link: event.link.clone(),
                organizer: event.organizer.clone(),
            });
        }
    }

    /// What belongs to calendars that are still there and switched on.
    pub fn for_calendars(&self, calendars: &[CalendarSource]) -> Ahead {
        let on = |key: &str| calendars.iter().any(|c| c.key == key && c.enabled);
        Ahead {
            holidays: self.holidays.iter().filter(|h| on(&h.calendar)).cloned().collect(),
            meetings: self.meetings.iter().filter(|m| on(&m.calendar)).cloned().collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

/// What [`merge`] needs to know about "now" and the local time zone.
pub struct Local<'a> {
    /// Epoch seconds.
    pub now: i64,
    /// Local date (`YYYY-MM-DD`) and minutes after midnight of an instant.
    pub place: &'a dyn Fn(i64) -> (String, u32),
}

pub fn block_id(key: &str, event_id: &str) -> String {
    format!("cal:{key}:{event_id}")
}

/// Fills the events of the fetched calendars into the timetable.
///
/// `fetched` holds, per calendar key, every event the service returned for
/// the sync window. A calendar that could not be fetched must be left out, so
/// that a passing failure does not empty the timetable.
///
/// The events were fetched while the timetable was free to change. If
/// Calendars, or one calendar, was switched off in the meantime, its meetings
/// still to come were removed then, and no later read looks at a calendar
/// that is off. So this one must not put them back: it leaves that calendar
/// as it is.
pub fn merge(state: &mut AppState, fetched: &[(String, Vec<RemoteEvent>)], local: &Local) -> Summary {
    let mut summary = Summary::default();
    let (now_date, now_min) = (local.place)(local.now);
    if !state.settings.calendar_sync {
        return summary;
    }

    for (key, events) in fetched {
        let Some(source) = state.calendars.iter().find(|c| &c.key == key && c.enabled).cloned() else {
            continue;
        };
        let mut present: HashSet<String> = HashSet::new();

        for event in events {
            let (date, start_min) = (local.place)(event.start);
            let (end_date, end_min) = (local.place)(event.end);
            // A block lives on one day: an event that runs past midnight ends at midnight here.
            let end_min = if end_date == date { end_min } else { 24 * 60 };
            if end_min <= start_min {
                continue;
            }
            let id = block_id(key, &event.id);
            present.insert(id.clone());

            match state.blocks.iter_mut().find(|b| b.id == id) {
                Some(block) => {
                    let moved = block.date != date || block.start_min != start_min || block.end_min != end_min;
                    let looks_different = block.title != event.title
                        || block.color != source.color
                        || block.muted != !source.ring
                        || block.join_url != event.join_url
                        || block.location != event.location;
                    if moved {
                        block.date = date;
                        block.start_min = start_min;
                        block.end_min = end_min;
                        // It rings again at its new time, unless the user already dealt with it.
                        if matches!(block.status, Status::Planned | Status::Missed) {
                            block.status = Status::Planned;
                            block.ring_count = 0;
                            block.next_ring_at = None;
                        }
                    }
                    block.title = event.title.clone();
                    block.color = source.color.clone();
                    block.muted = !source.ring;
                    block.join_url = event.join_url.clone();
                    if block.location != event.location {
                        // Somewhere else now: the travel time the user chose no longer fits.
                        block.location = event.location.clone();
                        block.travel_min = None;
                    }
                    if moved || looks_different {
                        summary.changed += 1;
                    }
                }
                None => {
                    // An event that is already over is not filled in after the
                    // fact. Nor is one that began on an earlier day (an overnight
                    // event first read after midnight): its block would be on
                    // that day, over at its midnight, and marked missed at once.
                    if event.end <= local.now || date < now_date {
                        continue;
                    }
                    state.blocks.push(Block {
                        id,
                        date,
                        start_min,
                        end_min,
                        title: event.title.clone(),
                        emoji: CALENDAR_EMOJI.to_string(),
                        color: source.color.clone(),
                        muted: !source.ring,
                        source_calendar: Some(key.clone()),
                        source_event: Some(event.id.clone()),
                        join_url: event.join_url.clone(),
                        location: event.location.clone(),
                        ..Block::default()
                    });
                    summary.added += 1;
                }
            }
        }

        // Gone from the calendar (deleted, cancelled or declined): removed
        // here too, unless it already started.
        let before = state.blocks.len();
        state.blocks.retain(|b| {
            !(b.source_calendar.as_deref() == Some(key.as_str()) && !present.contains(&b.id) && upcoming(b, &now_date, now_min))
        });
        summary.removed += before - state.blocks.len();
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::Scripted;
    use crate::http::Method;
    use serde_json::json;
    use std::collections::HashMap;

    fn api() -> Api {
        Api { google: "https://google.test/calendar/v3".into(), graph: "https://graph.test/v1.0".into() }
    }

    fn query(url: &str) -> HashMap<String, String> {
        Url::parse(url).unwrap().query_pairs().into_owned().collect()
    }

    // 2026-11-24 00:00:00 UTC. The tests treat local time as UTC.
    const DAY: i64 = 1_795_478_400;

    fn at(hour: i64, minute: i64) -> i64 {
        DAY + hour * 3600 + minute * 60
    }

    fn utc_place(epoch: i64) -> (String, u32) {
        let time = Utc.timestamp_opt(epoch, 0).unwrap();
        (time.format("%Y-%m-%d").to_string(), ((epoch.rem_euclid(86400)) / 60) as u32)
    }

    #[test]
    fn the_test_day_is_what_the_comments_say() {
        assert_eq!(utc_place(DAY), ("2026-11-24".to_string(), 0));
        assert_eq!(rfc3339(at(9, 30)), "2026-11-24T09:30:00Z");
    }

    #[test]
    fn google_calendars_are_listed_across_pages() {
        let transport = Scripted::new(|seen| {
            assert_eq!(seen.method, Method::Get);
            assert_eq!(seen.header("authorization"), Some("Bearer g-token"));
            let page = query(&seen.url).get("pageToken").cloned();
            match page.as_deref() {
                None => (
                    200,
                    json!({ "nextPageToken": "p2", "items": [
                        { "id": "pat@example.com", "summary": "pat@example.com", "summaryOverride": "Personal", "primary": true, "backgroundColor": "#0088AA" },
                        { "id": "", "summary": "broken entry" }
                    ]})
                    .to_string(),
                ),
                Some("p2") => (200, json!({ "items": [{ "id": "team@group.calendar.google.com", "summary": "Team", "backgroundColor": "teal" }] }).to_string()),
                other => panic!("unexpected page {other:?}"),
            }
        });
        let calendars = list_calendars(&transport, &api(), Provider::Google, "g-token").unwrap();
        assert_eq!(
            calendars,
            vec![
                RemoteCalendar { id: "pat@example.com".into(), name: "Personal".into(), color: "#0088aa".into(), primary: true },
                RemoteCalendar { id: "team@group.calendar.google.com".into(), name: "Team".into(), color: String::new(), primary: false },
            ]
        );
        let seen = transport.seen.lock().unwrap();
        assert!(seen[0].url.starts_with("https://google.test/calendar/v3/users/me/calendarList?"));
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn google_events_keep_only_real_timed_appointments() {
        let transport = Scripted::new(|_| {
            (
                200,
                json!({ "items": [
                    { "id": "standup_20261124T090000Z", "status": "confirmed", "summary": "Standup",
                      "start": { "dateTime": "2026-11-24T10:00:00+01:00" }, "end": { "dateTime": "2026-11-24T10:15:00+01:00" },
                      "hangoutLink": "https://meet.google.com/abc-defg-hij",
                      "attendees": [{ "email": "pat@example.com", "self": true, "responseStatus": "accepted" }] },
                    { "id": "allday", "summary": "Conference", "start": { "date": "2026-11-24" }, "end": { "date": "2026-11-25" } },
                    { "id": "cancelled", "status": "cancelled" },
                    { "id": "declined", "summary": "Optional sync",
                      "start": { "dateTime": "2026-11-24T11:00:00Z" }, "end": { "dateTime": "2026-11-24T12:00:00Z" },
                      "attendees": [{ "self": true, "responseStatus": "declined" }, { "responseStatus": "accepted" }] },
                    { "id": "office", "eventType": "workingLocation", "summary": "Office",
                      "start": { "dateTime": "2026-11-24T08:00:00Z" }, "end": { "dateTime": "2026-11-24T17:00:00Z" } },
                    { "id": "focus", "eventType": "focusTime", "summary": "  ",
                      "start": { "dateTime": "2026-11-24T13:00:00Z" }, "end": { "dateTime": "2026-11-24T15:00:00Z" },
                      "location": "Room 4", "conferenceData": { "entryPoints": [
                          { "entryPointType": "phone", "uri": "tel:+1-555-0100" },
                          { "entryPointType": "video", "uri": "https://zoom.us/j/123" }] } },
                    { "id": "backwards", "summary": "Broken",
                      "start": { "dateTime": "2026-11-24T16:00:00Z" }, "end": { "dateTime": "2026-11-24T15:00:00Z" } }
                ]})
                .to_string(),
            )
        });
        let events = list_events(&transport, &api(), Provider::Google, "t", "team@group.calendar.google.com", DAY, DAY + 86400).unwrap();
        assert_eq!(
            events.timed,
            vec![
                RemoteEvent {
                    id: "standup_20261124T090000Z".into(),
                    title: "Standup".into(),
                    start: at(9, 0),
                    end: at(9, 15),
                    join_url: Some("https://meet.google.com/abc-defg-hij".into()),
                    location: String::new(),
                    link: None,
                    organizer: None,
                },
                RemoteEvent {
                    id: "focus".into(),
                    title: "(No title)".into(),
                    start: at(13, 0),
                    end: at(15, 0),
                    join_url: Some("https://zoom.us/j/123".into()),
                    location: "Room 4".into(),
                    link: None,
                    organizer: None,
                },
            ]
        );
        let seen = transport.seen.lock().unwrap();
        // The calendar id is one segment of the path.
        assert!(seen[0].url.starts_with("https://google.test/calendar/v3/calendars/team@group.calendar.google.com/events?"), "{}", seen[0].url);
        // Characters that would change the path are escaped.
        assert_eq!(
            with_segments("https://x.test/v3", &["calendars", "a/b#c?d e", "events"]).unwrap().as_str(),
            "https://x.test/v3/calendars/a%2Fb%23c%3Fd%20e/events"
        );
        let q = query(&seen[0].url);
        assert_eq!(q["timeMin"], "2026-11-24T00:00:00Z");
        assert_eq!(q["timeMax"], "2026-11-25T00:00:00Z");
        assert_eq!(q["singleEvents"], "true");
        assert_eq!(q["orderBy"], "startTime");
    }

    #[test]
    fn microsoft_calendars_and_events_are_read_and_pages_followed_only_on_the_same_service() {
        let transport = Scripted::new(|seen| {
            assert_eq!(seen.header("authorization"), Some("Bearer ms-token"));
            if seen.url.contains("/me/calendars?") {
                return (200, json!({ "value": [
                    { "id": "AAMk=cal-1", "name": "Calendar", "hexColor": "#0078D4", "isDefaultCalendar": true },
                    { "id": "AAMk=cal-2", "name": "Birthdays", "hexColor": "" }
                ]}).to_string());
            }
            if seen.url.contains("page=2") {
                return (200, json!({ "value": [
                    { "id": "e3", "subject": "Retro", "isAllDay": false, "isCancelled": false,
                      "start": { "dateTime": "2026-11-24T16:00:00.0000000", "timeZone": "UTC" },
                      "end": { "dateTime": "2026-11-24T17:00:00.0000000", "timeZone": "UTC" },
                      "location": { "displayName": "https://contoso.zoom.us/j/9" } }
                ], "@odata.nextLink": "https://evil.test/v1.0/steal?page=3" }).to_string());
            }
            assert_eq!(seen.header("prefer"), Some("outlook.timezone=\"UTC\""));
            (200, json!({ "value": [
                { "id": "e1", "subject": "Planning", "isAllDay": false, "isCancelled": false, "showAs": "busy",
                  "responseStatus": { "response": "accepted" },
                  "start": { "dateTime": "2026-11-24T09:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-11-24T10:30:00.0000000", "timeZone": "UTC" },
                  "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/meetup-join/19%3ameeting" },
                  "location": { "displayName": "Microsoft Teams Meeting" } },
                { "id": "allday", "subject": "Holiday", "isAllDay": true,
                  "start": { "dateTime": "2026-11-24T00:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-11-25T00:00:00.0000000", "timeZone": "UTC" } },
                { "id": "cancelled", "subject": "Gone", "isCancelled": true,
                  "start": { "dateTime": "2026-11-24T11:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-11-24T12:00:00.0000000", "timeZone": "UTC" } },
                { "id": "declined", "subject": "No thanks", "responseStatus": { "response": "declined" },
                  "start": { "dateTime": "2026-11-24T11:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-11-24T12:00:00.0000000", "timeZone": "UTC" } },
                { "id": "oof", "subject": "Away", "showAs": "oof",
                  "start": { "dateTime": "2026-11-24T12:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-11-24T13:00:00.0000000", "timeZone": "UTC" } },
                { "id": "odd-zone", "subject": "Other zone",
                  "start": { "dateTime": "2026-11-24T12:00:00.0000000", "timeZone": "Pacific Standard Time" },
                  "end": { "dateTime": "2026-11-24T13:00:00.0000000", "timeZone": "Pacific Standard Time" } }
            ], "@odata.nextLink": "https://graph.test/v1.0/me/calendars/x/calendarView?page=2" }).to_string())
        });

        let calendars = list_calendars(&transport, &api(), Provider::Microsoft, "ms-token").unwrap();
        assert_eq!(calendars[0], RemoteCalendar { id: "AAMk=cal-1".into(), name: "Calendar".into(), color: "#0078d4".into(), primary: true });
        assert_eq!(calendars[1].color, "");

        let events = list_events(&transport, &api(), Provider::Microsoft, "ms-token", "AAMk=cal-1", DAY, DAY + 86400).unwrap();
        assert_eq!(
            events.timed,
            vec![
                RemoteEvent {
                    id: "e1".into(),
                    title: "Planning".into(),
                    start: at(9, 0),
                    end: at(10, 30),
                    join_url: Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting".into()),
                    location: "Microsoft Teams Meeting".into(),
                    link: None,
                    organizer: None,
                },
                RemoteEvent {
                    id: "e3".into(),
                    title: "Retro".into(),
                    start: at(16, 0),
                    end: at(17, 0),
                    join_url: Some("https://contoso.zoom.us/j/9".into()),
                    location: "https://contoso.zoom.us/j/9".into(),
                    link: None,
                    organizer: None,
                },
            ]
        );
        let seen = transport.seen.lock().unwrap();
        let first_events = &seen[1].url;
        assert!(first_events.starts_with("https://graph.test/v1.0/me/calendars/AAMk=cal-1/calendarView?"), "{first_events}");
        let q = query(first_events);
        assert_eq!(q["startDateTime"], "2026-11-24T00:00:00Z");
        assert_eq!(q["endDateTime"], "2026-11-25T00:00:00Z");
        assert!(q["$select"].contains("onlineMeeting") && !q["$select"].contains("body"));
        // Page 2 was followed; the link to another host was not, so the token never went there.
        assert_eq!(seen.len(), 3);
        assert!(seen.iter().all(|s| s.url.starts_with("https://graph.test/")));
    }

    #[test]
    fn a_refused_request_says_why() {
        let transport = Scripted::new(|_| (403, json!({ "error": { "code": "ErrorAccessDenied", "message": "Access is denied. Check credentials and try again." } }).to_string()));
        let error = list_events(&transport, &api(), Provider::Microsoft, "t", "c", DAY, DAY + 1).unwrap_err();
        assert_eq!(error, "Microsoft 365 could not give the events (error 403). Access was refused: check that calendar read access was granted. Access is denied. Check credentials and try again.");
        let transport = Scripted::new(|_| (401, "".to_string()));
        let error = list_calendars(&transport, &api(), Provider::Google, "t").unwrap_err();
        assert_eq!(error, "Google could not give the list of calendars (error 401). The sign-in was not accepted.");
    }

    #[test]
    fn only_https_links_become_meeting_links() {
        assert_eq!(https_link(&json!("https://meet.google.com/abc")), Some("https://meet.google.com/abc".into()));
        for bad in [json!("http://meet.example.com/x"), json!("javascript:alert(1)"), json!("file:///etc/passwd"), json!("Room 4"), json!("https://a.b/c and more"), json!(null), json!(7)] {
            assert_eq!(https_link(&bad), None, "{bad}");
        }
    }

    fn source(key: &str, provider: Provider) -> CalendarSource {
        CalendarSource {
            key: key.into(),
            provider,
            calendar_id: key.split_once(':').unwrap().1.into(),
            name: "Work".into(),
            color: "#0078d4".into(),
            enabled: true,
            ring: true,
        }
    }

    fn account(provider: Provider) -> crate::model::Account {
        crate::model::Account { provider, email: String::new(), connected_at: 1, last_sync_at: None, last_error: None }
    }

    fn event(id: &str, start: i64, end: i64) -> RemoteEvent {
        RemoteEvent { id: id.into(), title: format!("Event {id}"), start, end, join_url: None, location: String::new(), link: None, organizer: None }
    }

    fn state_with_work_calendar() -> AppState {
        let mut state = AppState::default();
        state.calendars.push(source("microsoft:work", Provider::Microsoft));
        state
    }

    fn local(now: i64) -> Local<'static> {
        Local { now, place: &utc_place }
    }

    #[test]
    fn events_become_blocks_that_follow_the_calendar() {
        let mut state = state_with_work_calendar();
        let mut planning = event("e1", at(9, 0), at(10, 30));
        planning.join_url = Some("https://teams.microsoft.com/l/meetup-join/1".into());
        let fetched = vec![("microsoft:work".to_string(), vec![planning.clone(), event("e2", at(14, 0), at(15, 0))])];

        let summary = merge(&mut state, &fetched, &local(at(8, 0)));
        assert_eq!(summary, Summary { added: 2, changed: 0, removed: 0 });
        let block = state.blocks.iter().find(|b| b.id == "cal:microsoft:work:e1").unwrap();
        assert_eq!((block.date.as_str(), block.start_min, block.end_min), ("2026-11-24", 540, 630));
        assert_eq!(block.title, "Event e1");
        assert_eq!(block.color, "#0078d4");
        assert!(!block.muted);
        assert_eq!(block.status, Status::Planned);
        assert_eq!(block.source_event.as_deref(), Some("e1"));
        assert_eq!(block.join_url.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/1"));
        assert_eq!(state.resolve(block).title, "Event e1");

        // The same answer again changes nothing.
        assert_eq!(merge(&mut state, &fetched, &local(at(8, 5))), Summary::default());

        // The meeting is renamed and moved; the other one is cancelled.
        planning.title = "Planning (moved)".into();
        planning.start = at(11, 0);
        planning.end = at(12, 0);
        let summary = merge(&mut state, &[("microsoft:work".to_string(), vec![planning])], &local(at(8, 10)));
        assert_eq!(summary, Summary { added: 0, changed: 1, removed: 1 });
        assert_eq!(state.blocks.len(), 1);
        assert_eq!((state.blocks[0].title.as_str(), state.blocks[0].start_min), ("Planning (moved)", 660));
    }

    #[test]
    fn what_the_user_did_with_a_block_is_kept() {
        let mut state = state_with_work_calendar();
        let fetched = vec![("microsoft:work".to_string(), vec![event("skipped", at(9, 0), at(10, 0)), event("answered", at(11, 0), at(12, 0)), event("missed", at(13, 0), at(14, 0))])];
        merge(&mut state, &fetched, &local(at(8, 0)));
        let set = |state: &mut AppState, event: &str, status: Status| {
            let block = state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some(event)).unwrap();
            block.status = status;
            block.ring_count = 2;
        };
        set(&mut state, "skipped", Status::Skipped);
        set(&mut state, "answered", Status::Active);
        set(&mut state, "missed", Status::Missed);

        // A plain re-sync keeps every status.
        merge(&mut state, &fetched, &local(at(11, 30)));
        let status = |state: &AppState, event: &str| state.blocks.iter().find(|b| b.source_event.as_deref() == Some(event)).unwrap().status;
        assert_eq!(status(&state, "skipped"), Status::Skipped);
        assert_eq!(status(&state, "answered"), Status::Active);
        assert_eq!(status(&state, "missed"), Status::Missed);

        // All three are moved later. Only the missed one rings again.
        let moved = vec![("microsoft:work".to_string(), vec![event("skipped", at(15, 0), at(16, 0)), event("answered", at(16, 0), at(17, 0)), event("missed", at(17, 0), at(18, 0))])];
        merge(&mut state, &moved, &local(at(11, 30)));
        assert_eq!(status(&state, "skipped"), Status::Skipped);
        assert_eq!(status(&state, "answered"), Status::Active);
        assert_eq!(status(&state, "missed"), Status::Planned);
        assert_eq!(state.blocks.iter().find(|b| b.source_event.as_deref() == Some("missed")).unwrap().ring_count, 0);
    }

    #[test]
    fn only_blocks_that_have_not_started_are_removed_with_their_event() {
        let mut state = state_with_work_calendar();
        let fetched = vec![("microsoft:work".to_string(), vec![event("earlier", at(9, 0), at(10, 0)), event("running", at(11, 0), at(12, 0)), event("later", at(15, 0), at(16, 0))])];
        merge(&mut state, &fetched, &local(at(8, 0)));
        state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some("earlier")).unwrap().status = Status::Done;

        // At 11:30 the calendar returns nothing at all for this calendar.
        let summary = merge(&mut state, &[("microsoft:work".to_string(), vec![])], &local(at(11, 30)));
        assert_eq!(summary.removed, 1);
        let left: Vec<_> = state.blocks.iter().filter_map(|b| b.source_event.as_deref()).collect();
        assert_eq!(left, ["earlier", "running"]);
    }

    #[test]
    fn a_skipped_meeting_goes_with_its_event_or_its_calendar() {
        let fetched = vec![(
            "microsoft:work".to_string(),
            vec![event("morning", at(9, 0), at(10, 0)), event("skipped", at(15, 0), at(16, 0)), event("leaving", at(17, 0), at(18, 0))],
        )];
        let planned_and_skipped = || {
            let mut state = state_with_work_calendar();
            merge(&mut state, &fetched, &local(at(8, 0)));
            // Deleting a calendar block marks it skipped.
            state.delete_block("cal:microsoft:work:morning");
            state.delete_block("cal:microsoft:work:skipped");
            // "Leaving now" on its time-to-leave ring: under way before its start.
            state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some("leaving")).unwrap().status = Status::Active;
            state
        };
        let events = |state: &AppState| -> Vec<String> { state.blocks.iter().filter_map(|b| b.source_event.clone()).collect() };
        let status = |state: &AppState, event: &str| state.blocks.iter().find(|b| b.source_event.as_deref() == Some(event)).unwrap().status;

        // Still in the calendar at 11:30: the skips are kept.
        let mut state = planned_and_skipped();
        assert_eq!(merge(&mut state, &fetched, &local(at(11, 30))), Summary::default());
        assert_eq!(status(&state, "morning"), Status::Skipped);
        assert_eq!(status(&state, "skipped"), Status::Skipped);

        // All three are cancelled. The skipped meeting still to come goes; the
        // one whose time has passed and the one already begun stay.
        let summary = merge(&mut state, &[("microsoft:work".to_string(), vec![])], &local(at(11, 30)));
        assert_eq!(summary.removed, 1);
        assert_eq!(events(&state), ["morning", "leaving"]);

        // The calendar is switched off, or leaves the account.
        let mut state = planned_and_skipped();
        assert_eq!(drop_upcoming(&mut state, "microsoft:work", "2026-11-24", 11 * 60 + 30), 1);
        assert_eq!(events(&state), ["morning", "leaving"]);

        // The account is disconnected.
        let mut state = planned_and_skipped();
        forget_account(&mut state, Provider::Microsoft, "2026-11-24", 11 * 60 + 30);
        assert_eq!(events(&state), ["morning", "leaving"]);

        // The skip went with the block: read again, the meeting is planned.
        state.calendars.push(source("microsoft:work", Provider::Microsoft));
        merge(&mut state, &fetched, &local(at(11, 30)));
        assert_eq!(status(&state, "skipped"), Status::Planned);
        assert_eq!(status(&state, "morning"), Status::Skipped);

        // At 15:00 sharp the skipped meeting has begun: it stays.
        let mut state = planned_and_skipped();
        assert_eq!(drop_upcoming(&mut state, "microsoft:work", "2026-11-24", 15 * 60), 0);

        // Before its start, a meeting marked done stays; one whose rings went
        // unanswered (a time-to-leave ring) goes like a skipped one.
        let mut state = planned_and_skipped();
        state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some("leaving")).unwrap().status = Status::Done;
        state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some("skipped")).unwrap().status = Status::Missed;
        assert_eq!(drop_upcoming(&mut state, "microsoft:work", "2026-11-24", 11 * 60 + 30), 1);
        assert_eq!(events(&state), ["morning", "leaving"]);
    }

    #[test]
    fn a_read_under_way_does_not_put_back_what_was_switched_off_meanwhile() {
        // A read takes a while: it notes which calendars of an account are
        // on, asks the service, and only then fills the events in. This is
        // what a read begun at 08:00 comes back with a minute later.
        let fetched = vec![
            ("microsoft:work".to_string(), vec![event("begun", at(7, 0), at(9, 0)), event("w", at(15, 0), at(16, 0))]),
            ("microsoft:home".to_string(), vec![event("h", at(17, 0), at(18, 0))]),
        ];
        let filled = || {
            let mut state = state_with_work_calendar();
            state.calendars.push(source("microsoft:home", Provider::Microsoft));
            merge(&mut state, &fetched, &local(at(7, 30)));
            state
        };
        let events = |state: &AppState| -> Vec<String> { state.blocks.iter().filter_map(|b| b.source_event.clone()).collect() };
        let mut late = fetched.clone();
        late[0].1[0].title = "Begun (renamed)".into();
        late[1].1[0].title = "Home (renamed)".into();

        // Meanwhile the work calendar is unticked: its meeting still to come goes.
        let mut state = filled();
        state.calendars[0].enabled = false;
        drop_upcoming(&mut state, "microsoft:work", "2026-11-24", 8 * 60);
        assert_eq!(events(&state), ["begun", "h"]);

        // The read does not bring it back. The account's other calendar is
        // kept up as before; what is left of the one switched off is not.
        assert_eq!(merge(&mut state, &late, &local(at(8, 1))), Summary { added: 0, changed: 1, removed: 0 });
        assert_eq!(events(&state), ["begun", "h"]);
        let titles: Vec<_> = state.blocks.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(titles, ["Event begun", "Home (renamed)"]);

        // Ticked again, the next read fills it in.
        state.calendars[0].enabled = true;
        assert_eq!(merge(&mut state, &fetched, &local(at(8, 2))).added, 1);
        assert_eq!(events(&state), ["begun", "h", "w"]);

        // While the Calendars feature is off, a read changes nothing at all,
        // whatever it comes back with.
        let mut state = filled();
        state.settings.calendar_sync = false;
        let before = state.blocks.clone();
        let nothing = [("microsoft:work".to_string(), vec![]), ("microsoft:home".to_string(), vec![])];
        assert_eq!(merge(&mut state, &nothing, &local(at(8, 1))), Summary::default());
        assert_eq!(merge(&mut state, &late, &local(at(8, 1))), Summary::default());
        assert_eq!(state.blocks, before);

        // Switching it off removed the meetings still to come: a read that
        // was under way then does not bring them back.
        for key in ["microsoft:work", "microsoft:home"] {
            drop_upcoming(&mut state, key, "2026-11-24", 8 * 60);
        }
        assert_eq!(merge(&mut state, &late, &local(at(8, 1))), Summary::default());
        assert_eq!(events(&state), ["begun"]);

        // Switched on again, the next read fills both in.
        state.settings.calendar_sync = true;
        assert_eq!(merge(&mut state, &fetched, &local(at(8, 2))).added, 2);
        assert_eq!(events(&state), ["begun", "w", "h"]);
    }

    #[test]
    fn a_calendar_list_that_arrives_after_its_account_was_disconnected_is_not_taken() {
        // Two accounts are connected; the Google one stays connected throughout.
        let mut state = AppState::default();
        state.accounts.push(account(Provider::Microsoft));
        state.accounts.push(account(Provider::Google));
        let remote = [RemoteCalendar { id: "main".into(), name: "Calendar".into(), color: String::new(), primary: true }];
        let fetched = [("microsoft:main".to_string(), vec![event("m", at(15, 0), at(16, 0))])];
        apply_calendar_list(&mut state, Provider::Microsoft, &remote, "2026-11-24", 480);
        assert_eq!(merge(&mut state, &fetched, &local(at(8, 0))).added, 1);

        // The Microsoft account is disconnected while a read is asking the
        // service for its calendars. The list that comes back is not taken ...
        forget_account(&mut state, Provider::Microsoft, "2026-11-24", 480);
        apply_calendar_list(&mut state, Provider::Microsoft, &remote, "2026-11-24", 480);
        assert!(state.calendars.is_empty());
        // ... so no calendar is left for that read's events to go to.
        assert_eq!(merge(&mut state, &fetched, &local(at(8, 1))), Summary::default());
        assert!(state.blocks.is_empty());

        // The account that is still connected has its list taken as before.
        apply_calendar_list(&mut state, Provider::Google, &remote, "2026-11-24", 480);
        assert_eq!(state.calendars.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["google:main"]);
    }

    #[test]
    fn a_calendar_that_was_not_fetched_is_left_alone() {
        let mut state = state_with_work_calendar();
        state.calendars.push(source("google:home", Provider::Google));
        merge(
            &mut state,
            &[("microsoft:work".to_string(), vec![event("w", at(15, 0), at(16, 0))]), ("google:home".to_string(), vec![event("h", at(17, 0), at(18, 0))])],
            &local(at(8, 0)),
        );
        assert_eq!(state.blocks.len(), 2);
        // Google could not be reached this time: only Microsoft is in the answer.
        merge(&mut state, &[("microsoft:work".to_string(), vec![event("w", at(15, 0), at(16, 0))])], &local(at(8, 10)));
        assert_eq!(state.blocks.len(), 2);
        // An unknown calendar key is ignored.
        assert_eq!(merge(&mut state, &[("google:unknown".to_string(), vec![event("x", at(19, 0), at(20, 0))])], &local(at(8, 10))), Summary::default());
    }

    #[test]
    fn past_events_are_not_filled_in_and_overnight_ones_stop_at_midnight() {
        let mut state = state_with_work_calendar();
        let fetched = vec![(
            "microsoft:work".to_string(),
            vec![
                event("over", at(7, 0), at(8, 0)),
                event("in-progress", at(9, 30), at(10, 30)),
                event("overnight", at(23, 0), at(25, 0)),
            ],
        )];
        merge(&mut state, &fetched, &local(at(10, 0)));
        let by_event = |e: &str| state.blocks.iter().find(|b| b.source_event.as_deref() == Some(e));
        assert!(by_event("over").is_none());
        assert_eq!(by_event("in-progress").unwrap().start_min, 570);
        let overnight = by_event("overnight").unwrap();
        assert_eq!((overnight.date.as_str(), overnight.start_min, overnight.end_min), ("2026-11-24", 1380, 1440));
    }

    #[test]
    fn an_event_that_began_on_an_earlier_day_is_not_filled_in() {
        // 00:30 on the 25th. Both events began on the 24th and are still running.
        let now = at(24, 30);
        let fetched = vec![("microsoft:work".to_string(), vec![event("overnight", at(23, 0), at(25, 0)), event("night-shift", at(22, 0), at(30, 0))])];

        // First seen now: a block for either would be on the day gone by,
        // over at its midnight, and marked missed at once.
        let mut state = state_with_work_calendar();
        assert_eq!(merge(&mut state, &fetched, &local(now)), Summary::default());
        assert!(state.blocks.is_empty());

        // Seen before midnight, the block is there, and stays as it is afterwards.
        let mut state = state_with_work_calendar();
        merge(&mut state, &fetched, &local(at(21, 0)));
        assert_eq!(state.blocks.len(), 2);
        state.blocks[0].status = Status::Active;
        let before = state.blocks.clone();
        assert_eq!(merge(&mut state, &fetched, &local(now)), Summary::default());
        assert_eq!(state.blocks, before);

        // A change to such an event still reaches its block.
        let mut renamed = fetched.clone();
        renamed[0].1[1].title = "Night shift (renamed)".into();
        assert_eq!(merge(&mut state, &renamed, &local(now)), Summary { added: 0, changed: 1, removed: 0 });
        let night_shift = state.blocks.iter().find(|b| b.source_event.as_deref() == Some("night-shift")).unwrap();
        assert_eq!((night_shift.title.as_str(), night_shift.date.as_str()), ("Night shift (renamed)", "2026-11-24"));

        // An event of today that is still to come or under way, or one of a
        // later day, is filled in as before.
        let ahead = vec![(
            "microsoft:work".to_string(),
            vec![event("early", at(24, 15), at(25, 0)), event("later", at(33, 0), at(34, 0)), event("tomorrow", at(57, 0), at(58, 0))],
        )];
        let mut state = state_with_work_calendar();
        assert_eq!(merge(&mut state, &ahead, &local(now)).added, 3);
        let dates: Vec<_> = state.blocks.iter().map(|b| b.date.as_str()).collect();
        assert_eq!(dates, ["2026-11-25", "2026-11-25", "2026-11-26"]);
    }

    #[test]
    fn an_events_location_comes_along_and_a_new_one_resets_the_travel_time() {
        let mut state = state_with_work_calendar();
        let mut offsite = event("offsite", at(15, 0), at(16, 0));
        offsite.location = "Client HQ, 9 Harbour Rd".into();
        merge(&mut state, &[("microsoft:work".to_string(), vec![offsite.clone()])], &local(at(8, 0)));
        assert_eq!(state.blocks[0].location, "Client HQ, 9 Harbour Rd");
        assert_eq!(state.location_of(&state.blocks[0]), "Client HQ, 9 Harbour Rd");

        // The travel time the user chose stays through syncs of the same event.
        state.blocks[0].travel_min = Some(30);
        assert_eq!(merge(&mut state, &[("microsoft:work".to_string(), vec![offsite.clone()])], &local(at(8, 5))), Summary::default());
        assert_eq!(state.blocks[0].travel_min, Some(30));

        // The meeting moves to another address: the old travel time is dropped.
        offsite.location = "Our office".into();
        assert_eq!(merge(&mut state, &[("microsoft:work".to_string(), vec![offsite])], &local(at(8, 10))).changed, 1);
        assert_eq!((state.blocks[0].location.as_str(), state.blocks[0].travel_min), ("Our office", None));
    }

    #[test]
    fn a_calendars_settings_reach_its_blocks() {
        let mut state = state_with_work_calendar();
        let fetched = vec![("microsoft:work".to_string(), vec![event("e", at(15, 0), at(16, 0))])];
        merge(&mut state, &fetched, &local(at(8, 0)));
        let calendar = state.calendars.iter_mut().find(|c| c.key == "microsoft:work").unwrap();
        calendar.ring = false;
        calendar.color = "#ff0000".into();
        assert_eq!(merge(&mut state, &fetched, &local(at(8, 5))).changed, 1);
        let block = &state.blocks[0];
        assert!(block.muted);
        assert_eq!(block.color, "#ff0000");
        assert!(state.resolve(block).muted);
    }

    #[test]
    fn the_calendar_list_follows_the_account() {
        let mut state = AppState::default();
        state.accounts.push(account(Provider::Microsoft));
        let remote = vec![
            RemoteCalendar { id: "main".into(), name: "Calendar".into(), color: "#112233".into(), primary: true },
            RemoteCalendar { id: "team".into(), name: "Team".into(), color: String::new(), primary: false },
        ];
        apply_calendar_list(&mut state, Provider::Microsoft, &remote, "2026-11-24", 480);
        assert_eq!(state.calendars.len(), 2);
        let main = &state.calendars[0];
        assert_eq!((main.key.as_str(), main.enabled, main.ring), ("microsoft:main", true, true));
        // Only the account's main calendar is switched on to begin with.
        assert!(!state.calendars[1].enabled);
        assert_eq!(state.calendars[1].color, "#0078d4");

        // The user's choices survive a refresh; names and colours follow the service.
        state.calendars[1].enabled = true;
        state.calendars[1].ring = false;
        merge(&mut state, &[("microsoft:team".to_string(), vec![event("t", at(15, 0), at(16, 0)), event("done", at(6, 0), at(9, 0))])], &local(at(8, 0)));
        state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some("done")).unwrap().status = Status::Active;
        let renamed = vec![remote[0].clone(), RemoteCalendar { id: "team".into(), name: "Team (renamed)".into(), color: "#445566".into(), primary: false }];
        apply_calendar_list(&mut state, Provider::Microsoft, &renamed, "2026-11-24", 480);
        assert_eq!((state.calendars[1].name.as_str(), state.calendars[1].enabled, state.calendars[1].ring), ("Team (renamed)", true, false));

        // The calendar disappears from the account: it is forgotten with its upcoming block.
        apply_calendar_list(&mut state, Provider::Microsoft, &remote[..1], "2026-11-24", 480);
        assert_eq!(state.calendars.len(), 1);
        let left: Vec<_> = state.blocks.iter().filter_map(|b| b.source_event.as_deref()).collect();
        assert_eq!(left, ["done"]);

        // Another provider's calendars are never touched.
        state.calendars.push(source("google:home", Provider::Google));
        apply_calendar_list(&mut state, Provider::Microsoft, &[], "2026-11-24", 480);
        assert_eq!(state.calendars.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["google:home"]);
    }

    #[test]
    fn disconnecting_forgets_the_account_but_not_the_past() {
        let mut state = state_with_work_calendar();
        state.calendars.push(source("google:home", Provider::Google));
        state.accounts.push(crate::model::Account { provider: Provider::Microsoft, email: "pat@contoso.com".into(), connected_at: 1, last_sync_at: None, last_error: None });
        merge(
            &mut state,
            &[("microsoft:work".to_string(), vec![event("past", at(6, 0), at(9, 0)), event("future", at(15, 0), at(16, 0))]), ("google:home".to_string(), vec![event("home", at(17, 0), at(18, 0))])],
            &local(at(8, 0)),
        );
        state.blocks.iter_mut().find(|b| b.source_event.as_deref() == Some("past")).unwrap().status = Status::Done;
        forget_account(&mut state, Provider::Microsoft, "2026-11-24", 480);
        assert!(state.accounts.is_empty());
        assert_eq!(state.calendars.len(), 1);
        let left: Vec<_> = state.blocks.iter().filter_map(|b| b.source_event.as_deref()).collect();
        assert_eq!(left, ["past", "home"]);
    }

    #[test]
    fn all_day_events_links_and_organizers_are_read() {
        let google = Scripted::new(|_| {
            (200, json!({ "items": [
                { "id": "xmas", "summary": "Christmas Day", "start": { "date": "2026-12-25" }, "end": { "date": "2026-12-26" } },
                { "id": "bad", "summary": "Backwards", "start": { "date": "2026-12-25" }, "end": { "date": "2026-12-25" } },
                { "id": "review", "summary": "Quarterly review", "htmlLink": "https://www.google.com/calendar/event?eid=abc",
                  "organizer": { "displayName": "Sam Lee", "email": "sam@example.com" },
                  "start": { "dateTime": "2026-11-24T11:00:00Z" }, "end": { "dateTime": "2026-11-24T12:00:00Z" } },
                { "id": "mine", "summary": "Mine", "htmlLink": "javascript:alert(1)", "organizer": { "self": true, "email": "pat@example.com" },
                  "start": { "dateTime": "2026-11-24T13:00:00Z" }, "end": { "dateTime": "2026-11-24T14:00:00Z" } }
            ]}).to_string())
        });
        let events = list_events(&google, &api(), Provider::Google, "t", "en.usa#holiday@group.v.calendar.google.com", DAY, DAY + 86400).unwrap();
        assert_eq!(
            events.days,
            vec![RemoteDay { id: "xmas".into(), title: "Christmas Day".into(), first: "2026-12-25".into(), until: "2026-12-26".into(), holiday: false }]
        );
        assert_eq!(
            events.timed.iter().map(|e| (e.id.as_str(), e.link.as_deref(), e.organizer.as_deref())).collect::<Vec<_>>(),
            [("review", Some("https://www.google.com/calendar/event?eid=abc"), Some("Sam Lee")), ("mine", None, None)]
        );

        let graph = Scripted::new(|seen| {
            assert!(query(&seen.url)["$select"].contains("webLink"));
            (200, json!({ "value": [
                { "id": "h1", "subject": "Boxing Day", "isAllDay": true, "categories": ["Holiday"], "showAs": "oof",
                  "start": { "dateTime": "2026-12-26T00:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-12-27T00:00:00.0000000", "timeZone": "UTC" } },
                { "id": "trip", "subject": "Trip", "isAllDay": true, "categories": [],
                  "start": { "dateTime": "2026-12-28T00:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-12-30T00:00:00.0000000", "timeZone": "UTC" } },
                { "id": "ops", "subject": "Monthly review", "isOrganizer": false,
                  "organizer": { "emailAddress": { "name": "", "address": "ops@contoso.com" } },
                  "webLink": "https://outlook.office365.com/owa/?itemid=AAMk%3D&exvsurl=1&path=/calendar/item",
                  "start": { "dateTime": "2026-11-24T11:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-11-24T12:00:00.0000000", "timeZone": "UTC" } }
            ]}).to_string())
        });
        let events = list_events(&graph, &api(), Provider::Microsoft, "t", "cal", DAY, DAY + 86400).unwrap();
        assert_eq!(events.days.iter().map(|d| (d.id.as_str(), d.first.as_str(), d.until.as_str(), d.holiday)).collect::<Vec<_>>(), [
            ("h1", "2026-12-26", "2026-12-27", true),
            ("trip", "2026-12-28", "2026-12-30", false)
        ]);
        assert_eq!(events.timed[0].organizer.as_deref(), Some("ops@contoso.com"));
        assert!(events.timed[0].link.as_deref().unwrap().starts_with("https://outlook.office365.com/owa/"));
    }

    #[test]
    fn holiday_calendars_are_known_and_switched_on_from_the_start() {
        assert!(is_holiday_calendar(Provider::Google, "en.usa#holiday@group.v.calendar.google.com", "Holidays in United States"));
        assert!(is_holiday_calendar(Provider::Microsoft, "AAMk=7", "United States holidays"));
        assert!(!is_holiday_calendar(Provider::Microsoft, "AAMk=8", "Calendar"));
        assert!(!is_holiday_calendar(Provider::Google, "team@group.calendar.google.com", "Team"));

        let mut state = AppState::default();
        state.accounts.push(account(Provider::Microsoft));
        let remote = [
            RemoteCalendar { id: "main".into(), name: "Calendar".into(), color: String::new(), primary: true },
            RemoteCalendar { id: "hol".into(), name: "United States holidays".into(), color: String::new(), primary: false },
            RemoteCalendar { id: "team".into(), name: "Team".into(), color: String::new(), primary: false },
        ];
        apply_calendar_list(&mut state, Provider::Microsoft, &remote, "2026-11-24", 480);
        let on: Vec<(&str, bool)> = state.calendars.iter().map(|c| (c.name.as_str(), c.enabled)).collect();
        assert_eq!(on, [("Calendar", true), ("United States holidays", true), ("Team", false)]);
        // Switched off by the user, it stays off.
        state.calendars[1].enabled = false;
        apply_calendar_list(&mut state, Provider::Microsoft, &remote, "2026-11-24", 480);
        assert!(!state.calendars[1].enabled);
    }

    #[test]
    fn holidays_and_meetings_of_the_coming_weeks_are_kept_per_calendar() {
        let holidays = CalendarSource { name: "United States holidays".into(), ..source("microsoft:hol", Provider::Microsoft) };
        let work = source("microsoft:work", Provider::Microsoft);
        let day = |id: &str, first: &str, until: &str, holiday: bool| RemoteDay {
            id: id.into(),
            title: id.into(),
            first: first.into(),
            until: until.into(),
            holiday,
        };
        let mut ahead = Ahead::default();
        ahead.update(
            &holidays,
            &Events {
                // A holiday calendar's timed events are not meetings.
                timed: vec![event("odd", at(9, 0), at(10, 0))],
                days: vec![day("Christmas Day", "2026-12-25", "2026-12-26", false), day("Long weekend", "2026-12-26", "2026-12-28", false)],
            },
            &utc_place,
        );
        ahead.update(
            &work,
            &Events {
                timed: vec![event("ops", at(11, 0), at(12, 0)), event("late", at(23, 0), at(25, 0))],
                // In an ordinary calendar only days marked as holidays count, and not a month away.
                days: vec![day("Trip", "2026-12-28", "2026-12-30", false), day("Holiday", "2026-12-31", "2027-01-01", true), day("Term", "2027-01-04", "2027-02-04", true)],
            },
            &utc_place,
        );
        let days: Vec<(&str, &str, &str)> = ahead.holidays.iter().map(|h| (h.calendar.as_str(), h.date.as_str(), h.name.as_str())).collect();
        assert_eq!(days, [
            ("microsoft:hol", "2026-12-25", "Christmas Day"),
            ("microsoft:hol", "2026-12-26", "Long weekend"),
            ("microsoft:hol", "2026-12-27", "Long weekend"),
            ("microsoft:work", "2026-12-31", "Holiday"),
        ]);
        let meetings: Vec<(&str, &str, u32, u32)> =
            ahead.meetings.iter().map(|m| (m.event_id.as_str(), m.date.as_str(), m.start_min, m.end_min)).collect();
        // One that runs past midnight ends there, as blocks do.
        assert_eq!(meetings, [("ops", "2026-11-24", 660, 720), ("late", "2026-11-24", 1380, 1440)]);

        // Read again, a calendar's earlier findings are replaced, not added to.
        ahead.update(&work, &Events::default(), &utc_place);
        assert!(ahead.meetings.is_empty() && ahead.holidays.len() == 3);

        // Only switched-on calendars that are still there count.
        let off = CalendarSource { enabled: false, ..holidays.clone() };
        assert!(ahead.for_calendars(&[off, work.clone()]).holidays.is_empty());
        assert_eq!(ahead.for_calendars(&[holidays, work]).holidays.len(), 3);
    }
}
