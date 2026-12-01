//! The scheduler's decisions, kept free of windows, clocks and files so they
//! can be tested: when a block rings, what an answer does, and what the
//! user's Buzz status should say.
//!
//! `main.rs` calls [`tick`] once a second and carries out the [`Effect`]s.

use crate::model::{AppState, Block, Status};
use chrono::{Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

/// "Now", in the three forms the scheduler needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    /// Epoch seconds.
    pub now: i64,
    /// Epoch seconds of today's local midnight.
    pub midnight: i64,
    /// Today's local date, `YYYY-MM-DD`.
    pub date: String,
}

impl Clock {
    pub fn system() -> Clock {
        let now = Local::now();
        let naive_midnight = now.date_naive().and_hms_opt(0, 0, 0).expect("midnight exists");
        // A day whose midnight does not exist (a clock change at 00:00) falls
        // back to counting the seconds since midnight.
        let midnight = Local
            .from_local_datetime(&naive_midnight)
            .earliest()
            .map(|t| t.timestamp())
            .unwrap_or_else(|| now.timestamp() - i64::from(now.time().num_seconds_from_midnight()));
        Clock { now: now.timestamp(), midnight, date: now.format("%Y-%m-%d").to_string() }
    }

    fn start_of(&self, block: &Block) -> i64 {
        self.midnight + i64::from(block.start_min) * 60
    }

    fn end_of(&self, block: &Block) -> i64 {
        self.midnight + i64::from(block.end_min) * 60
    }

    /// Minutes after local midnight.
    pub fn minute(&self) -> u32 {
        ((self.now - self.midnight).max(0) / 60).min(24 * 60 - 1) as u32
    }
}

fn clock_text(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RingKind {
    /// A block is starting: Answer, Running late or Decline.
    Start,
    /// "Test ring" in the settings.
    Test,
}

/// What the ring window shows.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ring {
    pub id: u64,
    pub kind: RingKind,
    pub block_id: Option<String>,
    pub title: String,
    pub emoji: String,
    pub color: String,
    /// Epoch seconds of the block's start and end, for "09:00 – 10:00".
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
    pub note: String,
    /// The ring closes by itself at this time (epoch seconds).
    pub until: i64,
    pub sound: bool,
    /// For a calendar block with a meeting link: the site the link goes to
    /// ("teams.microsoft.com"). The link itself stays with the block and is
    /// opened only when the user asks.
    pub join_host: Option<String>,
    /// For a block with travel time: the ring means "time to leave", this
    /// many minutes before the block starts.
    pub travel_min: Option<u32>,
    /// Where the block is, if it has a place.
    pub place: Option<String>,
}

/// The site a meeting link goes to, for showing on a button.
pub fn link_host(link: Option<&str>) -> Option<String> {
    let url = url::Url::parse(link?).ok()?;
    (url.scheme() == "https").then(|| url.host_str().map(str::to_string)).flatten()
}

/// Of the blocks given (those running now), the one that counts as current.
/// Calendars can double-book, so there may be several: the one that started
/// last wins, and a block of the user's own comes before a calendar block.
pub fn current_block<'a>(blocks: impl Iterator<Item = &'a Block>) -> Option<&'a Block> {
    blocks.max_by_key(|b| (b.start_min, !b.from_calendar()))
}

/// What the user's Buzz status says while a block is in progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuzzStatus {
    pub emoji: String,
    pub text: String,
    /// Epoch seconds when Buzz clears it by itself: the block's end.
    pub until: i64,
}

/// Retry a status that could not be set after this long, unless it changes first.
const BUZZ_RETRY_SECONDS: i64 = 5 * 60;
/// Longest block name put into a status.
const BUZZ_NAME_CHARS: usize = 60;

/// Keeping the Buzz status in step with the plan.
#[derive(Debug, Default)]
pub struct BuzzSync {
    /// What was last set successfully (`None`: nothing, or cleared).
    pub published: Option<BuzzStatus>,
    /// What was last asked for, whether or not it worked.
    pub attempted: Option<Option<BuzzStatus>>,
    /// A request is running on another thread.
    pub busy: bool,
    /// After a failure, not tried again before this time unless the status changes.
    pub retry_at: i64,
    /// Why the last request failed, for the settings.
    pub problem: Option<String>,
}

/// State that lives only while the app runs.
#[derive(Debug, Default)]
pub struct Runtime {
    pub ring: Option<Ring>,
    pub ring_seq: u64,
    /// The pause switch: no rings until this time.
    pub paused_until: Option<i64>,
    pub buzz: BuzzSync,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Show, update or close the ring window to match `Runtime::ring`.
    RingChanged,
    /// Write the state to disk and refresh the planner window.
    Save,
    /// Post an operating-system notification. Used where a ring would be
    /// wrong (quiet hours, an item that starts quietly).
    Notify { title: String, body: String },
    /// Set the user's Buzz status to this, or clear it (`None`), then call
    /// [`buzz_finished`].
    BuzzStatus(Option<BuzzStatus>),
}

#[derive(Default)]
struct Effects(Vec<Effect>);

impl Effects {
    fn push(&mut self, effect: Effect) {
        if !self.0.contains(&effect) {
            self.0.push(effect);
        }
    }
}

/// An answer from the ring window.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Response {
    /// Begin the block.
    Answer,
    /// Skip the block.
    Decline,
    /// Ring again in `minutes`.
    Late { minutes: u32 },
    Dismiss,
}

/// What the planner window can do to a block by hand.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum BlockAction {
    Start,
    Done,
    Skip,
    /// Back to "planned"; it rings again if its time has not passed.
    Reset,
}

/// The pause switch is on: nothing rings.
fn paused(rt: &Runtime, clock: &Clock) -> bool {
    rt.paused_until.is_some_and(|until| clock.now < until)
}

fn next_ring_id(rt: &mut Runtime) -> u64 {
    rt.ring_seq += 1;
    rt.ring_seq
}

/// Minutes before its start that a block rings to say "time to leave": its
/// travel time, while the travel feature is on.
fn leave_minutes(state: &AppState, block: &Block) -> u32 {
    if state.settings.travel { block.leave_minutes() } else { 0 }
}

/// Moves the plan forward to `clock.now`.
pub fn tick(state: &mut AppState, rt: &mut Runtime, clock: &Clock) -> Vec<Effect> {
    let mut fx = Effects::default();

    // 1. Blocks whose time has passed.
    for block in state.blocks.iter_mut() {
        let over = block.date.as_str() < clock.date.as_str()
            || (block.date == clock.date && clock.now >= clock.end_of(block));
        if over {
            let next = match block.status {
                Status::Planned => Status::Missed,
                Status::Active => Status::Done,
                other => other,
            };
            if next != block.status {
                block.status = next;
                fx.push(Effect::Save);
            }
        }
    }

    // 2a. The pause switch silences a ring that is showing. A block's ring comes
    //     back when the pause ends, if the block is still running then.
    let all_paused = paused(rt, clock);
    if all_paused {
        if let Some(ring) = rt.ring.clone().filter(|r| r.kind == RingKind::Start) {
            let id = ring.block_id.as_deref().unwrap_or_default();
            if let Some(block) = state.blocks.iter_mut().find(|b| b.id == id) {
                block.next_ring_at = rt.paused_until;
                block.ring_count = block.ring_count.saturating_sub(1);
            }
            rt.ring = None;
            fx.push(Effect::RingChanged);
            fx.push(Effect::Save);
        }
    }

    // 2b. A ring that timed out, or whose block was answered, moved or removed elsewhere.
    if let Some(ring) = rt.ring.clone() {
        let block = ring.block_id.as_deref().and_then(|id| state.blocks.iter().find(|b| b.id == id));
        let still_valid = match ring.kind {
            RingKind::Start => block.is_some_and(|b| b.status == Status::Planned && b.date == clock.date),
            RingKind::Test => true,
        };
        if !still_valid {
            rt.ring = None;
            fx.push(Effect::RingChanged);
        } else if clock.now >= ring.until {
            if ring.kind == RingKind::Start {
                let max_rings = state.settings.max_rings.max(1);
                let again_at = clock.now + i64::from(state.settings.re_ring_min.max(1)) * 60;
                let id = ring.block_id.as_deref().unwrap_or_default();
                if let Some(block) = state.blocks.iter_mut().find(|b| b.id == id) {
                    if block.ring_count >= max_rings {
                        block.status = Status::Missed;
                    } else {
                        block.next_ring_at = Some(again_at);
                    }
                    fx.push(Effect::Save);
                }
            }
            rt.ring = None;
            fx.push(Effect::RingChanged);
        }
    }

    // 3. Ring for a block that is due.
    if rt.ring.is_none() && !all_paused {
        let lead = i64::from(state.settings.ring_lead_min) * 60;
        let due = state
            .blocks
            .iter()
            .filter(|b| b.date == clock.date && b.status == Status::Planned)
            .filter(|b| {
                // With travel time the ring comes that much earlier: time to leave.
                let leave = i64::from(leave_minutes(state, b)) * 60;
                let ring_at = b.next_ring_at.unwrap_or(clock.start_of(b) - leave - lead);
                clock.now >= ring_at && clock.now < clock.end_of(b)
            })
            .min_by_key(|b| b.start_min)
            .map(|b| b.id.clone());
        if let Some(id) = due {
            let ring_seconds = i64::from(state.settings.ring_seconds.clamp(10, 300));
            let sound = state.settings.sound;
            let ring_id = next_ring_id(rt);
            let index = state.blocks.iter().position(|b| b.id == id).expect("block exists");
            let rules = state.resolve(&state.blocks[index]);
            let place = if state.settings.travel {
                crate::model::real_place(&state.location_of(&state.blocks[index]))
            } else {
                None
            };
            let quiet = state.settings.in_quiet_hours(clock.minute());
            let leave = leave_minutes(state, &state.blocks[index]);
            let block = &mut state.blocks[index];
            let travel = Some(leave).filter(|m| *m > 0 && clock.now < clock.start_of(block));
            if quiet || rules.muted {
                // No ring: the block simply begins, and a notification says so.
                block.status = Status::Active;
                block.next_ring_at = None;
                let why = if rules.muted { "this item starts quietly" } else { "quiet hours" };
                let body = match travel {
                    Some(minutes) => format!(
                        "{} to {}. Time to leave: about {minutes} minutes to get there. No ring ({why}).",
                        clock_text(block.start_min),
                        clock_text(block.end_min)
                    ),
                    None => format!(
                        "{} to {}. Started without ringing ({why}).",
                        clock_text(block.start_min),
                        clock_text(block.end_min)
                    ),
                };
                fx.push(Effect::Notify { title: format!("{} {}", rules.emoji, rules.title).trim().to_string(), body });
                fx.push(Effect::Save);
                return finish_tick(state, rt, clock, fx);
            }
            block.ring_count += 1;
            block.next_ring_at = None;
            rt.ring = Some(Ring {
                id: ring_id,
                kind: RingKind::Start,
                block_id: Some(id),
                title: rules.title,
                emoji: rules.emoji,
                color: rules.color,
                start_at: Some(clock.start_of(block)),
                end_at: Some(clock.end_of(block)),
                note: rules.note,
                until: clock.now + ring_seconds,
                sound,
                join_host: link_host(block.join_url.as_deref()),
                travel_min: travel,
                place,
            });
            fx.push(Effect::RingChanged);
            fx.push(Effect::Save);
        }
    }

    finish_tick(state, rt, clock, fx)
}

/// The last step of a tick: a pause that has run out is cleared, and the Buzz
/// status follows the block in progress.
fn finish_tick(state: &AppState, rt: &mut Runtime, clock: &Clock, mut fx: Effects) -> Vec<Effect> {
    if rt.paused_until.is_some() && !paused(rt, clock) {
        rt.paused_until = None;
        fx.push(Effect::Save);
    }
    if let Some(wanted) = buzz_request(state, rt, clock) {
        fx.push(Effect::BuzzStatus(wanted));
    }
    fx.0
}

/// What the Buzz status should say now: the block in progress (answered or
/// started, and running at this moment), or nothing. A meeting from a
/// calendar is "In a meeting": its title is not shared.
pub fn buzz_status(state: &AppState, clock: &Clock) -> Option<BuzzStatus> {
    if !state.settings.buzz {
        return None;
    }
    let running = state.blocks.iter().filter(|b| {
        b.status == Status::Active && b.date == clock.date && clock.start_of(b) <= clock.now && clock.now < clock.end_of(b)
    });
    let block = current_block(running)?;
    let until = clock_text(block.end_min);
    let (emoji, name) = if block.from_calendar() {
        ("📅".to_string(), "In a meeting".to_string())
    } else if state.settings.buzz_names {
        let rules = state.resolve(block);
        let name: String = rules.title.trim().chars().take(BUZZ_NAME_CHARS).collect();
        (rules.emoji, if name.is_empty() { "Busy".to_string() } else { name })
    } else {
        (String::new(), "Busy".to_string())
    };
    Some(BuzzStatus { emoji, text: format!("{name} until {until}"), until: clock.end_of(block) })
}

/// The status to ask Buzz for now, if it differs from what Buzz shows. A
/// status that has run out has been cleared by Buzz already. After a failure
/// the same request waits [`BUZZ_RETRY_SECONDS`]; a different one goes at once.
fn buzz_request(state: &AppState, rt: &mut Runtime, clock: &Clock) -> Option<Option<BuzzStatus>> {
    let wanted = buzz_status(state, clock);
    let showing = rt.buzz.published.clone().filter(|s| s.until > clock.now);
    if wanted == showing || rt.buzz.busy {
        return None;
    }
    let new_request = rt.buzz.attempted.as_ref() != Some(&wanted);
    if !new_request && clock.now < rt.buzz.retry_at {
        return None;
    }
    rt.buzz.busy = true;
    rt.buzz.attempted = Some(wanted.clone());
    Some(wanted)
}

/// The answer to an [`Effect::BuzzStatus`] request.
pub fn buzz_finished(rt: &mut Runtime, clock: &Clock, asked: Option<BuzzStatus>, outcome: Result<(), String>) {
    rt.buzz.busy = false;
    match outcome {
        Ok(()) => {
            rt.buzz.published = asked;
            rt.buzz.problem = None;
        }
        Err(problem) => {
            rt.buzz.retry_at = clock.now + BUZZ_RETRY_SECONDS;
            rt.buzz.problem = Some(problem);
        }
    }
}

/// Applies an answer from the ring window. Answers to a ring that is no
/// longer showing are ignored.
pub fn respond(state: &mut AppState, rt: &mut Runtime, clock: &Clock, ring_id: u64, response: Response) -> Vec<Effect> {
    let Some(ring) = rt.ring.clone().filter(|r| r.id == ring_id) else {
        return Vec::new();
    };
    if ring.kind == RingKind::Start {
        let block_id = ring.block_id.clone().unwrap_or_default();
        if let Some(block) = state.blocks.iter_mut().find(|b| b.id == block_id) {
            match response {
                Response::Answer => block.status = Status::Active,
                Response::Decline => block.status = Status::Skipped,
                Response::Late { minutes } => {
                    block.next_ring_at = Some(clock.now + i64::from(minutes.clamp(1, 120)) * 60);
                    block.ring_count = 0;
                }
                // Closed without an answer: it rings again like an unanswered ring.
                Response::Dismiss => {
                    block.next_ring_at = Some(clock.now + i64::from(state.settings.re_ring_min.max(1)) * 60);
                }
            }
        }
    }
    rt.ring = None;
    vec![Effect::RingChanged, Effect::Save]
}

/// A change made by hand in the planner.
pub fn block_action(state: &mut AppState, id: &str, action: BlockAction) -> Result<(), String> {
    let block = state.blocks.iter_mut().find(|b| b.id == id).ok_or("That block no longer exists.")?;
    match action {
        BlockAction::Start => block.status = Status::Active,
        BlockAction::Done => block.status = Status::Done,
        BlockAction::Skip => block.status = Status::Skipped,
        BlockAction::Reset => {
            block.status = Status::Planned;
            block.ring_count = 0;
            block.next_ring_at = None;
        }
    }
    Ok(())
}

/// Shows a sample ring (the "Test ring" button).
pub fn test_ring(state: &AppState, rt: &mut Runtime, clock: &Clock) -> Vec<Effect> {
    if rt.ring.is_some() {
        return Vec::new();
    }
    let id = next_ring_id(rt);
    rt.ring = Some(Ring {
        id,
        kind: RingKind::Test,
        block_id: None,
        title: "Test ring".into(),
        emoji: "🔔".into(),
        color: "#1971c2".into(),
        start_at: Some(clock.now),
        end_at: Some(clock.now + 3600),
        note: "This is what a block sounds and looks like when it starts.".into(),
        until: clock.now + 20,
        sound: state.settings.sound,
        join_host: None,
        travel_min: None,
        place: None,
    });
    vec![Effect::RingChanged]
}

/// The pause switch: no rings for `minutes`. 0 resumes.
pub fn pause_all(rt: &mut Runtime, clock: &Clock, minutes: u32) {
    rt.paused_until = (minutes > 0).then(|| clock.now + i64::from(minutes.min(7 * 24 * 60)) * 60);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Activity;

    const MIDNIGHT: i64 = 1_800_000_000;
    const DATE: &str = "2027-01-15";

    /// A clock at `hh:mm:ss` on the test day.
    fn at(h: i64, m: i64, s: i64) -> Clock {
        Clock { now: MIDNIGHT + h * 3600 + m * 60 + s, midnight: MIDNIGHT, date: DATE.into() }
    }

    fn item(id: &str, name: &str, emoji: &str) -> Activity {
        Activity { id: id.into(), name: name.into(), emoji: emoji.into(), default_minutes: 60, ..Activity::default() }
    }

    /// One "Deep work" block from 09:00 to 10:00, and a Workout item.
    fn planned() -> (AppState, Runtime) {
        let mut state = AppState::default();
        state.upsert_activity(item("deep-work", "Deep work", "🎯")).unwrap();
        state.upsert_activity(item("workout", "Workout", "🏋️")).unwrap();
        state
            .upsert_block(Block {
                id: "b1".into(),
                date: DATE.into(),
                start_min: 9 * 60,
                end_min: 10 * 60,
                activity_id: Some("deep-work".into()),
                ..Block::default()
            })
            .unwrap();
        (state, Runtime::default())
    }

    fn answer(state: &mut AppState, rt: &mut Runtime, clock: &Clock) {
        let id = rt.ring.as_ref().expect("ringing").id;
        respond(state, rt, clock, id, Response::Answer);
    }

    #[test]
    fn a_block_rings_when_it_starts_and_not_before() {
        let (mut state, mut rt) = planned();
        assert!(tick(&mut state, &mut rt, &at(8, 59, 59)).is_empty());
        assert!(rt.ring.is_none());

        let fx = tick(&mut state, &mut rt, &at(9, 0, 0));
        assert_eq!(fx, vec![Effect::RingChanged, Effect::Save]);
        let ring = rt.ring.clone().unwrap();
        assert_eq!(ring.kind, RingKind::Start);
        assert_eq!(ring.title, "Deep work");
        assert_eq!(ring.start_at, Some(MIDNIGHT + 9 * 3600));
        assert_eq!(ring.until, at(9, 0, 45).now);

        // While it rings nothing else happens.
        assert!(tick(&mut state, &mut rt, &at(9, 0, 10)).is_empty());
        assert_eq!(state.blocks[0].ring_count, 1);
    }

    #[test]
    fn the_lead_time_rings_early() {
        let (mut state, mut rt) = planned();
        state.settings.ring_lead_min = 1;
        assert!(tick(&mut state, &mut rt, &at(8, 58, 59)).is_empty());
        tick(&mut state, &mut rt, &at(8, 59, 0));
        assert_eq!(rt.ring.as_ref().map(|r| r.kind), Some(RingKind::Start));
    }

    #[test]
    fn answering_starts_the_block_and_it_is_done_at_its_end() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let fx = {
            let id = rt.ring.as_ref().unwrap().id;
            respond(&mut state, &mut rt, &at(9, 0, 5), id, Response::Answer)
        };
        assert_eq!(fx, vec![Effect::RingChanged, Effect::Save]);
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].status, Status::Active);

        // Nothing else happens while it runs.
        for minute in 1..60 {
            assert!(tick(&mut state, &mut rt, &at(9, minute, 0)).is_empty(), "minute {minute}");
        }
        tick(&mut state, &mut rt, &at(10, 0, 0));
        assert_eq!(state.blocks[0].status, Status::Done);
    }

    #[test]
    fn an_unanswered_ring_repeats_and_then_the_block_is_missed() {
        let (mut state, mut rt) = planned();
        // Ring 1 at 09:00:00, times out at 09:00:45, ring 2 two minutes later, and so on.
        tick(&mut state, &mut rt, &at(9, 0, 0));
        tick(&mut state, &mut rt, &at(9, 0, 45));
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].status, Status::Planned);
        assert!(tick(&mut state, &mut rt, &at(9, 2, 44)).is_empty());

        tick(&mut state, &mut rt, &at(9, 2, 45));
        assert_eq!(state.blocks[0].ring_count, 2);
        tick(&mut state, &mut rt, &at(9, 3, 30));
        tick(&mut state, &mut rt, &at(9, 5, 30));
        assert_eq!(state.blocks[0].ring_count, 3);
        assert!(rt.ring.is_some());

        // The third ring also goes unanswered.
        tick(&mut state, &mut rt, &at(9, 6, 15));
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].status, Status::Missed);
        // No fourth ring.
        tick(&mut state, &mut rt, &at(9, 30, 0));
        assert!(rt.ring.is_none());
    }

    #[test]
    fn running_late_rings_again_after_the_chosen_time() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let id = rt.ring.as_ref().unwrap().id;
        respond(&mut state, &mut rt, &at(9, 0, 10), id, Response::Late { minutes: 10 });
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].status, Status::Planned);

        assert!(tick(&mut state, &mut rt, &at(9, 10, 9)).is_empty());
        tick(&mut state, &mut rt, &at(9, 10, 10));
        assert_eq!(rt.ring.as_ref().map(|r| r.kind), Some(RingKind::Start));
        assert_eq!(state.blocks[0].ring_count, 1);
    }

    #[test]
    fn declining_skips_the_block() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let id = rt.ring.as_ref().unwrap().id;
        respond(&mut state, &mut rt, &at(9, 0, 3), id, Response::Decline);
        assert_eq!(state.blocks[0].status, Status::Skipped);
        for minute in 1..60 {
            assert!(tick(&mut state, &mut rt, &at(9, minute, 0)).is_empty());
        }
        tick(&mut state, &mut rt, &at(10, 0, 0));
        assert_eq!(state.blocks[0].status, Status::Skipped);
    }

    #[test]
    fn closing_the_ring_without_an_answer_rings_again_later() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let id = rt.ring.as_ref().unwrap().id;
        respond(&mut state, &mut rt, &at(9, 0, 3), id, Response::Dismiss);
        assert_eq!(state.blocks[0].status, Status::Planned);
        assert!(tick(&mut state, &mut rt, &at(9, 2, 2)).is_empty());
        tick(&mut state, &mut rt, &at(9, 2, 3));
        assert!(rt.ring.is_some());
    }

    #[test]
    fn an_answer_to_an_old_ring_is_ignored() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let fx = respond(&mut state, &mut rt, &at(9, 0, 3), 999, Response::Decline);
        assert!(fx.is_empty());
        assert_eq!(state.blocks[0].status, Status::Planned);
        assert!(rt.ring.is_some());
    }

    #[test]
    fn the_ring_closes_when_the_block_is_started_by_hand_or_removed() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        block_action(&mut state, "b1", BlockAction::Start).unwrap();
        assert_eq!(tick(&mut state, &mut rt, &at(9, 0, 1)), vec![Effect::RingChanged]);
        assert!(rt.ring.is_none());

        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        state.delete_block("b1");
        assert_eq!(tick(&mut state, &mut rt, &at(9, 0, 1)), vec![Effect::RingChanged]);
    }

    #[test]
    fn opening_the_app_late_rings_for_the_running_block_and_marks_older_ones() {
        let (mut state, mut rt) = planned();
        state
            .upsert_block(Block {
                id: "old".into(),
                date: "2027-01-14".into(),
                start_min: 600,
                end_min: 660,
                title: "Yesterday".into(),
                ..Block::default()
            })
            .unwrap();
        tick(&mut state, &mut rt, &at(9, 20, 0));
        assert_eq!(rt.ring.as_ref().and_then(|r| r.block_id.clone()).as_deref(), Some("b1"));
        let old = state.blocks.iter().find(|b| b.id == "old").unwrap();
        assert_eq!(old.status, Status::Missed);
    }

    #[test]
    fn the_next_block_rings_when_the_one_before_ends() {
        let (mut state, mut rt) = planned();
        state
            .upsert_block(Block {
                id: "b2".into(),
                date: DATE.into(),
                start_min: 10 * 60,
                end_min: 11 * 60,
                activity_id: Some("workout".into()),
                ..Block::default()
            })
            .unwrap();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        answer(&mut state, &mut rt, &at(9, 0, 5));
        tick(&mut state, &mut rt, &at(10, 0, 0));
        let ring = rt.ring.clone().unwrap();
        assert_eq!(ring.title, "Workout");
        assert_eq!(state.blocks[0].status, Status::Done);
    }

    #[test]
    fn the_test_ring_closes_by_itself_and_does_not_stack() {
        let (mut state, mut rt) = planned();
        assert_eq!(test_ring(&state, &mut rt, &at(8, 0, 0)), vec![Effect::RingChanged]);
        assert!(test_ring(&state, &mut rt, &at(8, 0, 1)).is_empty());
        assert_eq!(tick(&mut state, &mut rt, &at(8, 0, 20)), vec![Effect::RingChanged]);
        assert!(rt.ring.is_none());
    }

    #[test]
    fn an_item_that_starts_quietly_begins_without_a_ring() {
        let (mut state, mut rt) = planned();
        state.activities.iter_mut().find(|a| a.id == "deep-work").unwrap().muted = true;
        let fx = tick(&mut state, &mut rt, &at(9, 0, 0));
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].status, Status::Active);
        assert_eq!(state.blocks[0].ring_count, 0);
        assert_eq!(
            fx,
            vec![
                Effect::Notify {
                    title: "🎯 Deep work".into(),
                    body: "09:00 to 10:00. Started without ringing (this item starts quietly).".into(),
                },
                Effect::Save,
            ]
        );
    }

    #[test]
    fn nothing_rings_in_quiet_hours() {
        let (mut state, mut rt) = planned();
        state.settings.quiet_hours = true;
        state.settings.quiet_start_min = 8 * 60;
        state.settings.quiet_end_min = 9 * 60 + 30;

        let fx = tick(&mut state, &mut rt, &at(9, 0, 0));
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].status, Status::Active);
        assert!(matches!(&fx[0], Effect::Notify { body, .. } if body.ends_with("(quiet hours).")), "{fx:?}");
    }

    #[test]
    fn the_pause_switch_holds_rings_until_it_ends() {
        let (mut state, mut rt) = planned();
        pause_all(&mut rt, &at(8, 55, 0), 15);
        for (minute, second) in [(0, 0), (5, 0), (9, 59)] {
            assert!(tick(&mut state, &mut rt, &at(9, minute, second)).is_empty(), "09:{minute:02}");
            assert!(rt.ring.is_none());
        }
        assert_eq!(state.blocks[0].status, Status::Planned);
        // The pause ends at 09:10 with the block still running: it rings then.
        let fx = tick(&mut state, &mut rt, &at(9, 10, 0));
        assert!(fx.contains(&Effect::RingChanged), "{fx:?}");
        assert_eq!(rt.ring.as_ref().map(|r| r.kind), Some(RingKind::Start));
        assert_eq!(rt.paused_until, None);

        // Pausing while it rings closes the ring; it comes back afterwards.
        pause_all(&mut rt, &at(9, 10, 5), 5);
        let fx = tick(&mut state, &mut rt, &at(9, 10, 6));
        assert_eq!(fx, vec![Effect::RingChanged, Effect::Save]);
        assert!(rt.ring.is_none());
        assert_eq!(state.blocks[0].ring_count, 0);
        assert!(tick(&mut state, &mut rt, &at(9, 14, 0)).is_empty());
        tick(&mut state, &mut rt, &at(9, 15, 5));
        assert_eq!(rt.ring.as_ref().map(|r| r.kind), Some(RingKind::Start));

        // Resuming by hand works at once.
        pause_all(&mut rt, &at(9, 15, 6), 30);
        assert!(rt.paused_until.is_some());
        pause_all(&mut rt, &at(9, 15, 7), 0);
        assert_eq!(rt.paused_until, None);
    }

    /// A meeting from a calendar on the test day.
    fn meeting(id: &str, start_min: u32, end_min: u32) -> Block {
        Block {
            id: id.into(),
            date: DATE.into(),
            start_min,
            end_min,
            title: format!("Meeting {id}"),
            emoji: "📅".into(),
            source_calendar: Some("microsoft:work".into()),
            source_event: Some(id.into()),
            join_url: Some("https://teams.microsoft.com/l/meetup-join/1".into()),
            ..Block::default()
        }
    }

    #[test]
    fn a_calendar_block_rings_with_its_meeting_site() {
        let mut state = AppState::default();
        state.blocks.push(meeting("m1", 9 * 60, 9 * 60 + 30));
        let mut rt = Runtime::default();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let ring = rt.ring.clone().unwrap();
        assert_eq!(ring.title, "Meeting m1");
        assert_eq!(ring.join_host.as_deref(), Some("teams.microsoft.com"));
        // The link itself is not part of what the ring window is given.
        assert!(!serde_json::to_string(&ring).unwrap().contains("meetup-join"));
    }

    #[test]
    fn double_booked_blocks_ring_one_after_the_other() {
        let (mut state, mut rt) = planned(); // Deep work 09:00 to 10:00
        state.blocks.push(meeting("m1", 9 * 60, 9 * 60 + 30));
        state.blocks.push(meeting("m2", 9 * 60, 9 * 60 + 30));

        let mut rung = Vec::new();
        for second in 0..3 {
            tick(&mut state, &mut rt, &at(9, 0, second * 2));
            let ring = rt.ring.clone().expect("a ring for each block that is due");
            rung.push(ring.title.clone());
            respond(&mut state, &mut rt, &at(9, 0, second * 2 + 1), ring.id, Response::Answer);
        }
        rung.sort();
        assert_eq!(rung, ["Deep work", "Meeting m1", "Meeting m2"]);
        tick(&mut state, &mut rt, &at(9, 0, 10));
        assert!(rt.ring.is_none());
    }

    #[test]
    fn a_later_start_is_the_current_block_and_only_https_links_have_a_site() {
        let earlier = meeting("early", 9 * 60, 11 * 60);
        let later = meeting("late", 10 * 60, 10 * 60 + 30);
        let mut own = meeting("own", 10 * 60, 10 * 60 + 30);
        own.source_calendar = None;
        assert_eq!(current_block([&earlier, &later].into_iter()).unwrap().id, "late");
        assert_eq!(current_block([&own, &later, &earlier].into_iter()).unwrap().id, "own");
        assert_eq!(current_block([&later, &own].into_iter()).unwrap().id, "own");
        assert!(current_block(std::iter::empty()).is_none());

        assert_eq!(link_host(Some("https://meet.google.com/abc")).as_deref(), Some("meet.google.com"));
        assert_eq!(link_host(Some("http://meet.example.com/abc")), None);
        assert_eq!(link_host(Some("not a link")), None);
        assert_eq!(link_host(None), None);
    }

    #[test]
    fn a_block_with_travel_time_rings_when_it_is_time_to_leave() {
        let (mut state, mut rt) = planned(); // Deep work 09:00 to 10:00
        state.blocks[0].location = "Library, 3 Park Lane".into();
        state.blocks[0].travel_min = Some(25);

        assert!(tick(&mut state, &mut rt, &at(8, 34, 59)).is_empty());
        tick(&mut state, &mut rt, &at(8, 35, 0));
        let ring = rt.ring.clone().unwrap();
        assert_eq!(ring.kind, RingKind::Start);
        assert_eq!(ring.travel_min, Some(25));
        assert_eq!(ring.place.as_deref(), Some("Library, 3 Park Lane"));
        assert_eq!(ring.start_at, Some(MIDNIGHT + 9 * 3600));

        // "On my way": the block is in progress and does not ring again at its start.
        answer(&mut state, &mut rt, &at(8, 35, 10));
        assert_eq!(state.blocks[0].status, Status::Active);
        assert!(tick(&mut state, &mut rt, &at(9, 0, 0)).is_empty());
    }

    #[test]
    fn with_travel_switched_off_a_block_rings_at_its_start() {
        let (mut state, mut rt) = planned();
        state.settings.travel = false;
        state.blocks[0].location = "Library, 3 Park Lane".into();
        state.blocks[0].travel_min = Some(25);
        assert!(tick(&mut state, &mut rt, &at(8, 35, 0)).is_empty());
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let ring = rt.ring.clone().unwrap();
        assert_eq!((ring.travel_min, ring.place), (None, None));
    }

    #[test]
    fn the_lead_time_adds_to_the_travel_time_and_a_late_ring_is_a_plain_one() {
        let (mut state, mut rt) = planned();
        state.blocks[0].travel_min = Some(20);
        state.settings.ring_lead_min = 5;
        assert!(tick(&mut state, &mut rt, &at(8, 34, 59)).is_empty());
        tick(&mut state, &mut rt, &at(8, 35, 0));
        assert_eq!(rt.ring.as_ref().and_then(|r| r.travel_min), Some(20));

        // The app is opened only after the block began: no point in "time to leave".
        let (mut state, mut rt) = planned();
        state.blocks[0].travel_min = Some(20);
        tick(&mut state, &mut rt, &at(9, 10, 0));
        let ring = rt.ring.clone().unwrap();
        assert_eq!((ring.kind, ring.travel_min), (RingKind::Start, None));
    }

    #[test]
    fn a_quiet_block_with_travel_time_says_when_to_leave() {
        let (mut state, mut rt) = planned();
        state.blocks[0].travel_min = Some(15);
        state.activities.iter_mut().find(|a| a.id == "deep-work").unwrap().muted = true;
        let fx = tick(&mut state, &mut rt, &at(8, 45, 0));
        assert!(rt.ring.is_none());
        assert!(
            matches!(&fx[0], Effect::Notify { body, .. } if body == "09:00 to 10:00. Time to leave: about 15 minutes to get there. No ring (this item starts quietly)."),
            "{fx:?}"
        );
    }

    #[test]
    fn the_windows_messages_are_understood() {
        // Exactly what src/ring/Ring.tsx and src/planner send.
        let parse = |json: &str| serde_json::from_str::<Response>(json).unwrap();
        assert_eq!(parse(r#"{"kind":"answer"}"#), Response::Answer);
        assert_eq!(parse(r#"{"kind":"decline"}"#), Response::Decline);
        assert_eq!(parse(r#"{"kind":"late","minutes":10}"#), Response::Late { minutes: 10 });
        assert_eq!(parse(r#"{"kind":"dismiss"}"#), Response::Dismiss);
        assert!(serde_json::from_str::<Response>(r#"{"kind":"hang-up"}"#).is_err());

        for (json, action) in [
            (r#""start""#, BlockAction::Start),
            (r#""done""#, BlockAction::Done),
            (r#""skip""#, BlockAction::Skip),
            (r#""reset""#, BlockAction::Reset),
        ] {
            assert_eq!(serde_json::from_str::<BlockAction>(json).unwrap(), action);
        }
    }

    #[test]
    fn the_ring_window_gets_the_fields_it_reads() {
        let (mut state, mut rt) = planned();
        tick(&mut state, &mut rt, &at(9, 0, 0));
        let json = serde_json::to_value(rt.ring.as_ref().unwrap()).unwrap();
        assert_eq!(json["kind"], "start");
        assert_eq!(json["blockId"], "b1");
        assert_eq!(json["title"], "Deep work");
        assert_eq!(json["startAt"], MIDNIGHT + 9 * 3600);
        assert_eq!(json["endAt"], MIDNIGHT + 10 * 3600);
        assert_eq!(json["until"], MIDNIGHT + 9 * 3600 + 45);
        assert_eq!(json["sound"], true);
        assert!(json["joinHost"].is_null());
        assert!(json["travelMin"].is_null() && json["place"].is_null());
    }

    fn buzz_on() -> (AppState, Runtime) {
        let (mut state, rt) = planned();
        state.settings.buzz = true;
        (state, rt)
    }

    fn buzz_effects(fx: &[Effect]) -> Vec<Option<BuzzStatus>> {
        fx.iter().filter_map(|e| if let Effect::BuzzStatus(s) = e { Some(s.clone()) } else { None }).collect()
    }

    #[test]
    fn the_buzz_status_shows_the_block_in_progress_until_its_end() {
        let (mut state, mut rt) = buzz_on();
        // Ringing is not yet doing it.
        let fx = tick(&mut state, &mut rt, &at(9, 0, 0));
        assert!(buzz_effects(&fx).is_empty());
        answer(&mut state, &mut rt, &at(9, 0, 5));
        let fx = tick(&mut state, &mut rt, &at(9, 0, 6));
        let wanted = BuzzStatus { emoji: "🎯".into(), text: "Deep work until 10:00".into(), until: MIDNIGHT + 10 * 3600 };
        assert_eq!(buzz_effects(&fx), [Some(wanted.clone())]);
        // Asked once, not again while the request runs or after it worked.
        assert!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 0, 7))).is_empty());
        buzz_finished(&mut rt, &at(9, 0, 8), Some(wanted), Ok(()));
        assert!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 30, 0))).is_empty());
        // At its end Buzz clears it by itself: nothing to ask.
        assert!(buzz_effects(&tick(&mut state, &mut rt, &at(10, 0, 0))).is_empty());
        assert_eq!(state.blocks[0].status, Status::Done);
    }

    #[test]
    fn ending_a_block_early_or_switching_buzz_off_clears_the_status() {
        let (mut state, mut rt) = buzz_on();
        block_action(&mut state, "b1", BlockAction::Start).unwrap();
        let fx = tick(&mut state, &mut rt, &at(9, 5, 0));
        let wanted = buzz_effects(&fx).pop().unwrap();
        buzz_finished(&mut rt, &at(9, 5, 1), wanted, Ok(()));

        block_action(&mut state, "b1", BlockAction::Done).unwrap();
        assert_eq!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 20, 0))), [None]);
        buzz_finished(&mut rt, &at(9, 20, 1), None, Ok(()));
        assert!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 21, 0))).is_empty());

        let (mut state, mut rt) = buzz_on();
        block_action(&mut state, "b1", BlockAction::Start).unwrap();
        let wanted = buzz_effects(&tick(&mut state, &mut rt, &at(9, 5, 0))).pop().unwrap();
        buzz_finished(&mut rt, &at(9, 5, 1), wanted, Ok(()));
        state.settings.buzz = false;
        assert_eq!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 6, 0))), [None]);
    }

    #[test]
    fn meetings_and_hidden_names_say_less() {
        let (mut state, mut rt) = buzz_on();
        let mut call = meeting("m1", 9 * 60, 9 * 60 + 30);
        call.title = "Salary review with Sam".into();
        call.status = Status::Active;
        state.blocks = vec![call];
        let fx = tick(&mut state, &mut rt, &at(9, 1, 0));
        assert_eq!(
            buzz_effects(&fx),
            [Some(BuzzStatus { emoji: "📅".into(), text: "In a meeting until 09:30".into(), until: MIDNIGHT + 9 * 3600 + 1800 })]
        );

        let (mut state, _) = buzz_on();
        state.settings.buzz_names = false;
        state.blocks[0].status = Status::Active;
        let status = buzz_status(&state, &at(9, 1, 0)).unwrap();
        assert_eq!((status.emoji.as_str(), status.text.as_str()), ("", "Busy until 10:00"));
        // Off: nothing, whatever runs.
        state.settings.buzz = false;
        assert_eq!(buzz_status(&state, &at(9, 1, 0)), None);
    }

    #[test]
    fn a_status_that_could_not_be_set_is_tried_again_later_or_when_it_changes() {
        let (mut state, mut rt) = buzz_on();
        block_action(&mut state, "b1", BlockAction::Start).unwrap();
        let wanted = buzz_effects(&tick(&mut state, &mut rt, &at(9, 0, 0))).pop().unwrap();
        buzz_finished(&mut rt, &at(9, 0, 1), wanted, Err("not paired".into()));
        assert_eq!(rt.buzz.problem.as_deref(), Some("not paired"));
        assert!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 4, 59))).is_empty());
        let again = buzz_effects(&tick(&mut state, &mut rt, &at(9, 5, 1))).pop().unwrap();
        buzz_finished(&mut rt, &at(9, 5, 2), again, Err("not paired".into()));
        // A different status goes at once.
        state.activities.iter_mut().find(|a| a.id == "deep-work").unwrap().name = "Writing".into();
        let fx = tick(&mut state, &mut rt, &at(9, 6, 0));
        assert_eq!(buzz_effects(&fx).pop().flatten().map(|s| s.text), Some("Writing until 10:00".to_string()));
        // Nothing reached Buzz, so when the block ends there is nothing to clear.
        buzz_finished(&mut rt, &at(9, 6, 1), None, Err("not paired".into()));
        block_action(&mut state, "b1", BlockAction::Done).unwrap();
        assert!(buzz_effects(&tick(&mut state, &mut rt, &at(9, 7, 0))).is_empty());
    }

    #[test]
    fn the_system_clock_is_consistent() {
        let clock = Clock::system();
        assert!(clock.midnight <= clock.now && clock.now - clock.midnight < 25 * 3600);
        assert_eq!(clock.date.len(), 10);
    }
}
