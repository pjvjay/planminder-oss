//! Works out where getting from one place to the next needs time, so the
//! planner can suggest it.
//!
//! A day is walked through in order. Whenever a block is at a different place
//! from the block before it (or from where the day starts), that is a
//! [`Leg`]: from where, to where, how long it takes if that is known, and how
//! much room the plan leaves for it. The user decides per block: accept a
//! travel time (the block then rings early, as "time to leave"), or say that
//! none is needed.
//!
//! Travel times between two places are remembered, so each pair is looked up
//! only once. Nothing here talks to the maps service; `main.rs` does, for the
//! pairs [`lookups_needed`] names.

use crate::model::{place_key, real_place, AppState, Status, TravelMode, TravelSource, TravelTime, MAX_TRAVEL_MINUTES};
use serde::Serialize;

/// A place that could not be found is asked about again after this long.
const RETRY_UNKNOWN_AFTER: i64 = 24 * 3600;

/// What is known about how long a leg takes.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Lookup {
    /// A time is known.
    Known,
    /// It is being looked up, or will be shortly.
    Pending,
    /// The maps service could not place one of the two.
    Unknown,
    /// Lookups are switched off and no time was entered.
    Off,
}

/// Getting to one block from where the user was before it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Leg {
    /// The block to get to.
    pub block_id: String,
    pub date: String,
    pub from: String,
    pub to: String,
    /// The block before it, or `None` when the trip starts from home.
    pub from_block_id: Option<String>,
    /// Minutes between the end of the block before and this block's start.
    /// `None` when the trip starts from home.
    pub gap_min: Option<i64>,
    pub lookup: Lookup,
    pub estimate_min: Option<u32>,
    pub estimate_source: Option<TravelSource>,
    /// "76 km", or why there is no estimate.
    pub estimate_detail: String,
    /// What the user decided on the block: `None` undecided, 0 no travel.
    pub travel_min: Option<u32>,
}

fn remembered<'a>(state: &'a AppState, from: &str, to: &str, mode: TravelMode) -> Option<&'a TravelTime> {
    let (from, to) = (place_key(from), place_key(to));
    let exact = state.travel_times.iter().find(|t| t.mode == mode && t.from == from && t.to == to);
    // The way back takes about as long; better than not knowing.
    exact.or_else(|| state.travel_times.iter().find(|t| t.mode == mode && t.from == to && t.to == from && t.minutes.is_some()))
}

/// Every leg in the plan, in order of date and time. None while the travel
/// feature is switched off.
pub fn legs(state: &AppState, now: i64) -> Vec<Leg> {
    if !state.settings.travel {
        return Vec::new();
    }
    let mode = state.settings.travel_mode;
    let home = real_place(&state.settings.home);
    let mut blocks: Vec<_> = state.blocks.iter().filter(|b| b.status != Status::Skipped).collect();
    blocks.sort_by(|a, b| (&a.date, a.start_min, a.end_min, &a.id).cmp(&(&b.date, b.start_min, b.end_min, &b.id)));

    let mut result = Vec::new();
    let mut date = "";
    // The last place of the day so far, and the block that was there.
    let mut before: Option<(String, &crate::model::Block)> = None;
    for block in blocks {
        if block.date != date {
            date = &block.date;
            before = None;
        }
        // A block without a place does not move the user: they stay where they were.
        let Some(place) = real_place(&state.location_of(block)) else {
            continue;
        };
        let origin = match &before {
            Some((from, previous)) => Some((from.clone(), Some(*previous))),
            None => home.clone().map(|from| (from, None)),
        };
        if let Some((from, previous)) = origin.filter(|(from, _)| place_key(from) != place_key(&place)) {
            let known = remembered(state, &from, &place, mode);
            let lookup = match known {
                Some(time) if time.minutes.is_some() => Lookup::Known,
                Some(time) if now - time.looked_up_at < RETRY_UNKNOWN_AFTER => Lookup::Unknown,
                _ if state.settings.travel_lookup => Lookup::Pending,
                _ => Lookup::Off,
            };
            result.push(Leg {
                block_id: block.id.clone(),
                date: block.date.clone(),
                from,
                to: place.clone(),
                from_block_id: previous.map(|b| b.id.clone()),
                gap_min: previous.map(|b| i64::from(block.start_min) - i64::from(b.end_min)),
                lookup,
                estimate_min: known.and_then(|t| t.minutes),
                estimate_source: known.filter(|t| t.minutes.is_some()).map(|t| t.source),
                estimate_detail: known.map(|t| t.detail.clone()).unwrap_or_default(),
                travel_min: block.travel_min,
            });
        }
        before = Some((place, block));
    }
    result
}

/// The pairs of places (as typed) whose travel time should be looked up now:
/// legs from `today` on that the user has not decided, a few at a time.
pub fn lookups_needed(state: &AppState, today: &str, now: i64, limit: usize) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for leg in legs(state, now) {
        if leg.date.as_str() < today || leg.travel_min.is_some() || leg.lookup != Lookup::Pending {
            continue;
        }
        let seen = pairs.iter().any(|(from, to)| place_key(from) == place_key(&leg.from) && place_key(to) == place_key(&leg.to));
        if !seen {
            pairs.push((leg.from, leg.to));
        }
        if pairs.len() >= limit {
            break;
        }
    }
    pairs
}

/// Remembers a travel time for a pair of places, replacing what was known.
pub fn remember(
    state: &mut AppState,
    from: &str,
    to: &str,
    mode: TravelMode,
    minutes: Option<u32>,
    source: TravelSource,
    detail: &str,
    now: i64,
) {
    let (from, to) = (place_key(from), place_key(to));
    if from.is_empty() || to.is_empty() || from == to {
        return;
    }
    state.travel_times.retain(|t| !(t.mode == mode && t.from == from && t.to == to));
    state.travel_times.push(TravelTime {
        from,
        to,
        mode,
        minutes: minutes.map(|m| m.clamp(1, MAX_TRAVEL_MINUTES)),
        source,
        detail: detail.chars().filter(|c| !c.is_control()).take(120).collect(),
        looked_up_at: now,
    });
}

/// The user's decision for one block: `Some(n)` leave `n` minutes early,
/// `Some(0)` no travel needed, `None` back to undecided. A time the user
/// typed that differs from the estimate is remembered for that pair of
/// places, so the same trip is suggested with their number next time.
pub fn decide(state: &mut AppState, block_id: &str, minutes: Option<u32>, now: i64) -> Result<(), String> {
    let minutes = minutes.map(|m| m.min(MAX_TRAVEL_MINUTES));
    let leg = legs(state, now).into_iter().find(|leg| leg.block_id == block_id);
    let block = state.blocks.iter_mut().find(|b| b.id == block_id).ok_or("That block no longer exists.")?;
    let was = block.leave_minutes();
    block.travel_min = minutes;
    // Leaving at a different time: a block that has not started rings again then.
    if block.leave_minutes() != was && matches!(block.status, Status::Planned | Status::Missed) {
        block.status = Status::Planned;
        block.ring_count = 0;
        block.next_ring_at = None;
    }
    if let (Some(leg), Some(chosen)) = (leg, minutes.filter(|m| *m > 0)) {
        if leg.estimate_min != Some(chosen) {
            let mode = state.settings.travel_mode;
            remember(state, &leg.from, &leg.to, mode, Some(chosen), TravelSource::Manual, "your own time", now);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Block;

    const NOW: i64 = 1_800_000_000;
    const DAY: &str = "2026-11-27";

    fn at(id: &str, start_min: u32, end_min: u32, location: &str) -> Block {
        Block {
            id: id.into(),
            date: DAY.into(),
            start_min,
            end_min,
            title: id.into(),
            location: location.into(),
            ..Block::default()
        }
    }

    fn day(blocks: Vec<Block>) -> AppState {
        AppState { blocks, ..AppState::default() }
    }

    #[test]
    fn a_change_of_place_is_a_leg_and_staying_put_is_not() {
        let state = day(vec![
            at("standup", 540, 570, "Office, 1 Market St"),
            at("review", 570, 630, "office,  1 market st"),
            at("lunch", 720, 780, ""),
            at("gym", 1050, 1110, "City Gym"),
            at("library", 1110, 1170, "Riverside Library"),
        ]);
        let legs = legs(&state, NOW);
        let summary: Vec<_> = legs.iter().map(|l| (l.block_id.as_str(), l.from.as_str(), l.to.as_str(), l.gap_min)).collect();
        assert_eq!(
            summary,
            [
                // Lunch has no place, so the trip to the gym starts at the office, after the review.
                ("gym", "office, 1 market st", "City Gym", Some(420)),
                ("library", "City Gym", "Riverside Library", Some(0)),
            ]
        );
        assert_eq!(legs[0].from_block_id.as_deref(), Some("review"));
        assert!(legs.iter().all(|l| l.lookup == Lookup::Pending && l.estimate_min.is_none()));
    }

    #[test]
    fn the_first_trip_of_a_day_starts_at_home_if_home_is_set() {
        let mut state = day(vec![at("gym", 420, 480, "City Gym"), at("home-office", 540, 600, "12 Elm Road")]);
        assert_eq!(legs(&state, NOW).len(), 1);

        state.settings.home = "12 Elm Road".into();
        let legs = legs(&state, NOW);
        assert_eq!(legs.len(), 2);
        assert_eq!((legs[0].block_id.as_str(), legs[0].from.as_str(), legs[0].from_block_id.clone(), legs[0].gap_min), ("gym", "12 Elm Road", None, None));
        // Back at home afterwards.
        assert_eq!((legs[1].block_id.as_str(), legs[1].to.as_str()), ("home-office", "12 Elm Road"));
        // A day that starts at home has no trip to make.
        let at_home = day(vec![at("desk", 540, 600, "12 elm road")]);
        let mut at_home = at_home;
        at_home.settings.home = "12 Elm Road".into();
        assert!(super::legs(&at_home, NOW).is_empty());
    }

    #[test]
    fn online_meetings_skipped_blocks_and_other_days_do_not_count() {
        let mut skipped = at("dentist", 600, 660, "Dental Clinic");
        skipped.status = Status::Skipped;
        let mut next_day = at("gym", 420, 480, "City Gym");
        next_day.date = "2026-11-28".into();
        let state = day(vec![
            at("office", 540, 570, "Office"),
            skipped,
            at("call", 660, 690, "Microsoft Teams Meeting"),
            at("link", 690, 720, "https://meet.google.com/abc"),
            at("still-office", 780, 840, "Office"),
            next_day,
        ]);
        // Nothing on the first day leaves the office; the next day starts fresh (no home set).
        assert!(legs(&state, NOW).is_empty());
    }

    #[test]
    fn a_remembered_time_is_used_in_both_directions() {
        let mut state = day(vec![at("gym", 420, 480, "City Gym"), at("library", 540, 600, "Riverside Library"), at("gym-again", 660, 720, "City Gym")]);
        remember(&mut state, "City Gym", "Riverside Library", TravelMode::Driving, Some(25), TravelSource::Maps, "14 km", NOW);
        let legs = legs(&state, NOW);
        assert_eq!(legs.len(), 2);
        for leg in &legs {
            assert_eq!((leg.lookup, leg.estimate_min, leg.estimate_source), (Lookup::Known, Some(25), Some(TravelSource::Maps)));
        }
        assert_eq!(legs[0].estimate_detail, "14 km");
        // Another way of travelling is another question.
        state.settings.travel_mode = TravelMode::Walking;
        assert!(super::legs(&state, NOW).iter().all(|l| l.lookup == Lookup::Pending));
        assert!(lookups_needed(&state, DAY, NOW, 10).len() == 2);
    }

    #[test]
    fn only_undecided_upcoming_trips_are_looked_up_once_each() {
        let mut state = day(vec![
            at("gym", 420, 480, "City Gym"),
            at("library", 540, 600, "Riverside Library"),
            at("gym-2", 660, 720, "City Gym"),
            at("library-2", 780, 840, "riverside library"),
            at("office", 900, 960, "Office"),
        ]);
        state.blocks[4].travel_min = Some(0);
        let pairs = lookups_needed(&state, DAY, NOW, 10);
        assert_eq!(
            pairs,
            [("City Gym".to_string(), "Riverside Library".to_string()), ("Riverside Library".to_string(), "City Gym".to_string())]
        );
        assert_eq!(lookups_needed(&state, DAY, NOW, 1).len(), 1);
        // A day that is over is not looked up, and neither is anything with lookups off.
        assert!(lookups_needed(&state, "2026-11-28", NOW, 10).is_empty());
        state.settings.travel_lookup = false;
        assert!(lookups_needed(&state, DAY, NOW, 10).is_empty());
        assert!(legs(&state, NOW).iter().all(|l| l.lookup == Lookup::Off));
    }

    #[test]
    fn a_place_that_was_not_found_is_not_asked_about_again_for_a_day() {
        let mut state = day(vec![at("gym", 420, 480, "City Gym"), at("party", 540, 600, "Sam's place")]);
        remember(&mut state, "City Gym", "Sam's place", TravelMode::Driving, None, TravelSource::Maps, "Sam's place was not found", NOW);
        let leg = &legs(&state, NOW + 3600)[0];
        assert_eq!((leg.lookup, leg.estimate_min, leg.estimate_detail.as_str()), (Lookup::Unknown, None, "Sam's place was not found"));
        assert!(lookups_needed(&state, DAY, NOW + 3600, 10).is_empty());
        assert_eq!(lookups_needed(&state, DAY, NOW + 25 * 3600, 10).len(), 1);
    }

    #[test]
    fn accepting_travel_time_makes_the_block_ring_early_and_a_typed_time_is_remembered() {
        let mut state = day(vec![at("gym", 420, 480, "City Gym"), at("library", 540, 600, "Riverside Library")]);
        remember(&mut state, "City Gym", "Riverside Library", TravelMode::Driving, Some(25), TravelSource::Maps, "14 km", NOW);
        state.blocks[1].status = Status::Missed;
        state.blocks[1].ring_count = 3;

        // Accepting the estimate as it is changes nothing that is remembered.
        decide(&mut state, "library", Some(25), NOW).unwrap();
        assert_eq!(state.blocks[1].travel_min, Some(25));
        assert_eq!((state.blocks[1].status, state.blocks[1].ring_count), (Status::Planned, 0));
        assert_eq!(state.travel_times.len(), 1);
        assert_eq!(state.travel_times[0].source, TravelSource::Maps);
        assert!(lookups_needed(&state, DAY, NOW, 10).is_empty());

        // The user knows better: 40 minutes. That is what this trip is from now on.
        decide(&mut state, "library", Some(40), NOW).unwrap();
        let leg = &legs(&state, NOW)[0];
        assert_eq!((leg.travel_min, leg.estimate_min, leg.estimate_source), (Some(40), Some(40), Some(TravelSource::Manual)));

        // "No travel needed", and back to undecided.
        decide(&mut state, "library", Some(0), NOW).unwrap();
        assert_eq!(state.blocks[1].leave_minutes(), 0);
        decide(&mut state, "library", None, NOW).unwrap();
        assert_eq!(state.blocks[1].travel_min, None);
        assert_eq!(legs(&state, NOW)[0].estimate_min, Some(40));
        assert!(decide(&mut state, "gone", Some(5), NOW).is_err());
    }

    #[test]
    fn a_block_that_already_started_keeps_its_status_when_travel_changes() {
        let mut state = day(vec![at("gym", 420, 480, "City Gym"), at("library", 540, 600, "Riverside Library")]);
        state.blocks[1].status = Status::Active;
        decide(&mut state, "library", Some(20), NOW).unwrap();
        assert_eq!(state.blocks[1].status, Status::Active);
        state.blocks[1].status = Status::Done;
        decide(&mut state, "library", Some(0), NOW).unwrap();
        assert_eq!(state.blocks[1].status, Status::Done);
    }

    #[test]
    fn remembered_times_are_kept_tidy() {
        let mut state = AppState::default();
        remember(&mut state, "  City  Gym ", "Office", TravelMode::Driving, Some(0), TravelSource::Maps, "0 km\u{7}", NOW);
        remember(&mut state, "city gym", "office", TravelMode::Driving, Some(100_000), TravelSource::Manual, "", NOW + 5);
        remember(&mut state, "Office", "office ", TravelMode::Driving, Some(5), TravelSource::Manual, "", NOW);
        remember(&mut state, "", "Office", TravelMode::Driving, Some(5), TravelSource::Manual, "", NOW);
        assert_eq!(state.travel_times.len(), 1);
        let time = &state.travel_times[0];
        assert_eq!((time.from.as_str(), time.to.as_str(), time.minutes, time.source), ("city gym", "office", Some(MAX_TRAVEL_MINUTES), TravelSource::Manual));
    }
}
