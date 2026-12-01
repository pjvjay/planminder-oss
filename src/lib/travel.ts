// How getting from one block to the next is worded and drawn in the planner.
// Which blocks need a trip, and how long it takes, is worked out on the Rust
// side (src-tauri/src/travel.rs); this only reads its `Leg`s.

import type { Leg, TravelMode } from "../types";
import { shortPlace } from "./plan";

export const TRAVEL_ICON: Record<TravelMode, string> = { driving: "🚗", walking: "🚶", transit: "🚌" };
export const TRAVEL_BY: Record<TravelMode, string> = {
  driving: "by car",
  walking: "on foot",
  transit: "by public transport",
};

export interface Trip {
  /** Minutes of travel to show: the user's own if they set one, else the estimate. */
  minutes: number;
  /** The user has set this travel time on the block; otherwise it is a suggestion. */
  accepted: boolean;
  /** Minute of the day to leave at; below 0 would be the evening before. */
  leaveMin: number;
  /** By how many minutes the trip is longer than the free time before the block; 0 if it fits. */
  shortBy: number;
}

/**
 * The trip to show before a block that starts at `startMin`, or null when
 * there is none to show: the user said no travel is needed, or no time is
 * known yet.
 */
export function tripFor(leg: Leg, startMin: number): Trip | null {
  if (leg.travelMin === 0) return null;
  const minutes = leg.travelMin ?? leg.estimateMin;
  if (!minutes || minutes <= 0) return null;
  return {
    minutes,
    accepted: leg.travelMin !== null,
    leaveMin: startMin - minutes,
    shortBy: leg.gapMin === null ? 0 : Math.max(minutes - Math.max(leg.gapMin, 0), 0),
  };
}

/** True while a leg is something to put in front of the user: undecided, or decided but it does not fit. */
export function needsAttention(leg: Leg, startMin: number): boolean {
  if (leg.travelMin === null) return true;
  const trip = tripFor(leg, startMin);
  return trip !== null && trip.shortBy > 0;
}

/** "from City Gym", or "from home" for the first trip of a day. */
export function fromText(leg: Leg): string {
  return leg.fromBlockId === null ? "from home" : `from ${shortPlace(leg.from)}`;
}

/** One sentence on what is known about how long a leg takes. */
export function estimateText(leg: Leg, mode: TravelMode): string {
  const detail = leg.estimateDetail.trim();
  switch (leg.lookup) {
    case "known":
      return `About ${leg.estimateMin} min ${TRAVEL_BY[mode]} ${fromText(leg)}${detail ? ` (${detail})` : ""}.`;
    case "pending":
      return `Looking up the way ${fromText(leg)}…`;
    case "unknown":
      return `No travel time was found ${fromText(leg)}${detail ? `: ${detail}` : ""}.`;
    case "off":
      return `This is somewhere else than before (${fromText(leg)}). Travel lookups are off.`;
  }
}
