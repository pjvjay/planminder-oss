// Planning rules the timetable uses while dragging: where a dropped block
// lands, how far it can be stretched, and how a week's targets are counted.

import type { Activity, Block } from "../types";
import { DAY_MINUTES } from "./time";

/** Blocks snap to this many minutes. */
export const SNAP = 15;
/** The shortest block the timetable makes. */
export const MIN_LENGTH = 15;

export interface Slot {
  startMin: number;
  endMin: number;
}

export function snap(minutes: number, step = SNAP): number {
  return Math.round(minutes / step) * step;
}

export function overlaps(a: Slot, b: Slot): boolean {
  return a.startMin < b.endMin && b.startMin < a.endMin;
}

/**
 * Where a block of `length` minutes lands when dropped at `start` on a day
 * that already holds `taken`. Blocks never overlap:
 *  - a drop inside another block moves to just after it;
 *  - with `shrink`, a block that would run into the next one is cut short
 *    (a new block fills the gap that is there); without it, a block that does
 *    not fit is refused (a moved block keeps its length).
 * Returns null when there is no room.
 */
export function placeBlock(taken: Slot[], start: number, length: number, shrink: boolean): Slot | null {
  const sorted = [...taken].sort((a, b) => a.startMin - b.startMin);
  let startMin = Math.min(Math.max(snap(start), 0), DAY_MINUTES - MIN_LENGTH);
  for (const slot of sorted) {
    if (slot.startMin <= startMin && startMin < slot.endMin) startMin = slot.endMin;
  }
  let endMin = startMin + length;
  const next = sorted.find((slot) => slot.startMin >= startMin);
  const limit = Math.min(next ? next.startMin : DAY_MINUTES, DAY_MINUTES);
  if (endMin > limit) {
    if (!shrink) return null;
    endMin = limit;
  }
  if (endMin - startMin < MIN_LENGTH) return null;
  return { startMin, endMin };
}

/**
 * The block drawn by pressing on empty time at `anchor` and dragging to
 * `current` (in either direction). It grows in whole steps, is at least one
 * step long, and stops at the blocks in `taken`. Null if the press was inside
 * one of them.
 */
export function drawSlot(taken: Slot[], anchor: number, current: number): Slot | null {
  if (taken.some((slot) => slot.startMin <= anchor && anchor < slot.endMin)) return null;
  const down = Math.floor(anchor / SNAP) * SNAP;
  let startMin: number;
  let endMin: number;
  if (current >= anchor) {
    startMin = down;
    endMin = Math.max(Math.ceil(current / SNAP) * SNAP, startMin + MIN_LENGTH);
  } else {
    endMin = down + SNAP;
    startMin = Math.min(Math.floor(current / SNAP) * SNAP, endMin - MIN_LENGTH);
  }
  const floor = taken.filter((slot) => slot.endMin <= anchor).reduce((latest, slot) => Math.max(latest, slot.endMin), 0);
  const ceiling = taken
    .filter((slot) => slot.startMin > anchor)
    .reduce((earliest, slot) => Math.min(earliest, slot.startMin), DAY_MINUTES);
  startMin = Math.max(startMin, floor, 0);
  endMin = Math.min(endMin, ceiling, DAY_MINUTES);
  return endMin - startMin >= MIN_LENGTH ? { startMin, endMin } : null;
}

/** A new block of the user's own for `slot` on `date`: for a prepared item, or a one-off still to be named. */
export function blankBlock(date: string, slot: Slot, activity: Activity | null): Block {
  return {
    id: crypto.randomUUID(),
    date,
    startMin: slot.startMin,
    endMin: slot.endMin,
    activityId: activity?.id ?? null,
    title: "",
    emoji: activity ? "" : "📌",
    color: activity ? "" : "#868e96",
    muted: false,
    note: "",
    status: "planned",
    ringCount: 0,
    nextRingAt: null,
    sourceCalendar: null,
    sourceEvent: null,
    joinUrl: null,
    location: "",
    travelMin: null,
  };
}

/** The end a block gets when its lower edge is dragged to `end`. */
export function resizeEnd(taken: Slot[], block: Slot, end: number): number {
  const next = taken
    .filter((slot) => slot.startMin > block.startMin)
    .reduce((nearest, slot) => Math.min(nearest, slot.startMin), DAY_MINUTES);
  return Math.min(Math.max(snap(end), block.startMin + MIN_LENGTH), next);
}

export interface Column {
  /** 0-based column, and how many columns its group of overlapping blocks has. */
  column: number;
  columns: number;
}

/**
 * Side-by-side columns for blocks that overlap (a calendar can double-book).
 * Blocks that touch or overlap, directly or through others, form a group; each
 * block takes the first column that is free at its start, and the whole group
 * shares one width.
 */
export function layoutColumns(blocks: (Slot & { id: string })[]): Map<string, Column> {
  const sorted = [...blocks].sort((a, b) => a.startMin - b.startMin || b.endMin - a.endMin || a.id.localeCompare(b.id));
  const layout = new Map<string, Column>();
  let group: { id: string; column: number }[] = [];
  let columnEnds: number[] = [];
  let groupEnd = -1;
  const close = () => {
    for (const member of group) layout.set(member.id, { column: member.column, columns: columnEnds.length });
    group = [];
    columnEnds = [];
  };
  for (const block of sorted) {
    if (block.startMin >= groupEnd) close();
    let column = columnEnds.findIndex((end) => end <= block.startMin);
    if (column === -1) column = columnEnds.length;
    columnEnds[column] = block.endMin;
    group.push({ id: block.id, column });
    groupEnd = Math.max(groupEnd, block.endMin);
  }
  close();
  return layout;
}

export interface Resolved {
  title: string;
  emoji: string;
  color: string;
  note: string;
  /** Starts without a ring. */
  muted: boolean;
  activity: Activity | null;
}

/**
 * How a block looks and rings: from its prepared item if it has one, else its
 * own fields. The same rule as `AppState::resolve` in src-tauri/src/model.rs.
 */
export function resolveBlock(block: Block, activities: Activity[]): Resolved {
  const activity = block.activityId ? activities.find((a) => a.id === block.activityId) ?? null : null;
  if (activity) {
    return {
      title: activity.name,
      emoji: activity.emoji,
      color: activity.color,
      note: activity.note,
      muted: activity.muted,
      activity,
    };
  }
  return {
    title: block.title,
    emoji: block.emoji,
    color: block.color,
    note: block.note,
    muted: block.muted,
    activity: null,
  };
}

/** How often an item is planned on the given days. Skipped blocks do not count. */
export function plannedCount(blocks: Block[], activityId: string, days: string[]): number {
  return blocks.filter(
    (b) => b.activityId === activityId && b.status !== "skipped" && days.includes(b.date),
  ).length;
}

/** Where a block happens: its own location, else its item's. */
export function locationOf(block: Block, activities: Activity[]): string {
  if (block.location.trim()) return block.location.trim();
  const activity = block.activityId ? activities.find((a) => a.id === block.activityId) : undefined;
  return activity?.location.trim() ?? "";
}

const NOT_A_PLACE = [
  "://",
  "www.",
  "microsoft teams",
  "teams meeting",
  "zoom",
  "google meet",
  "meet.google",
  "webex",
  "online",
  "virtual",
  "phone call",
  "conference call",
];

/**
 * A location text as somewhere to travel to, or null if it is not one: empty,
 * a link, or the name of an online meeting. The same rule as `real_place` in
 * src-tauri/src/model.rs, which is the one that decides.
 */
export function realPlace(text: string): string | null {
  const place = text.trim().replace(/\s+/g, " ");
  const lower = place.toLowerCase();
  return place && !NOT_A_PLACE.some((marker) => lower.includes(marker)) ? place : null;
}

/** "3 Park Lane, Springfield" -> "3 Park Lane": enough to recognise a place in a tight spot. */
export function shortPlace(place: string, limit = 28): string {
  const first = place.split(",")[0].trim();
  return first.length > limit ? `${first.slice(0, limit - 1)}…` : first;
}
