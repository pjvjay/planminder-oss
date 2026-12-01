// Meetings that fall on a public holiday, and free times to move them to.
// The holidays and meetings come from the calendar sync, which reads them for
// the coming weeks; nothing here talks to the Rust side.

import type { Block, Holiday, Meeting } from "../types";
import { addDays, fromDateKey } from "./time";

/** A meeting on a holiday, and where it could go instead. */
export interface OnHoliday {
  meeting: Meeting;
  /** The holiday's names on that day ("Christmas Day"). */
  names: string[];
  /** The calendars they come from, by key. */
  calendars: string[];
  /** Free times on working days nearby, earlier first. */
  options: Option[];
}

export interface Option {
  date: string;
  startMin: number;
  endMin: number;
}

/** How far either side of the holiday free times are looked for, in days. */
const SEARCH_DAYS = 21;

/** What a kept meeting is remembered by. */
export function keptKey(meeting: Pick<Meeting, "calendar" | "eventId">): string {
  return `${meeting.calendar}|${meeting.eventId}`;
}

/** The holidays on `date`, each name once. */
export function holidaysOn(date: string, holidays: Holiday[]): Holiday[] {
  const found: Holiday[] = [];
  for (const holiday of holidays) {
    if (holiday.date === date && !found.some((h) => h.name.toLowerCase() === holiday.name.toLowerCase())) found.push(holiday);
  }
  return found;
}

/** Monday to Friday unless the settings say otherwise. */
const WEEKDAYS = [1, 2, 3, 4, 5];

/** One of the working days (0 = Sunday), and not a holiday. */
export function isWorkingDay(date: string, holidays: Holiday[], workingDays: number[] = WEEKDAYS): boolean {
  return workingDays.includes(fromDateKey(date).getDay()) && !holidays.some((h) => h.date === date);
}

/** Whether `startMin..endMin` on `date` is clear of meetings and of the plan's own blocks. */
function isFree(date: string, startMin: number, endMin: number, meetings: Meeting[], blocks: Block[]): boolean {
  const clash = (other: { startMin: number; endMin: number }) => other.startMin < endMin && startMin < other.endMin;
  return (
    !meetings.some((m) => m.date === date && clash(m)) &&
    !blocks.some((b) => b.date === date && b.status !== "skipped" && clash(b))
  );
}

/**
 * Where a meeting on a holiday could go: the same time on the nearest working
 * day (as the settings have them) before it and after it that is free then. Only days still to come, and
 * only up to `until`, the last day the calendars were read for: beyond it
 * nothing is known about what is free.
 */
export function suggestTimes(
  meeting: Meeting,
  context: { meetings: Meeting[]; blocks: Block[]; holidays: Holiday[]; workingDays?: number[] },
  now: { today: string; minute: number },
  until: string,
): Option[] {
  const { startMin, endMin } = meeting;
  const others = context.meetings.filter((m) => !(m.calendar === meeting.calendar && m.eventId === meeting.eventId));
  const fits = (date: string) =>
    isWorkingDay(date, context.holidays, context.workingDays) &&
    (date > now.today || (date === now.today && startMin > now.minute)) &&
    date <= until &&
    isFree(date, startMin, endMin, others, context.blocks);
  const options: Option[] = [];
  for (const direction of [-1, 1]) {
    for (let step = 1; step <= SEARCH_DAYS; step += 1) {
      const date = addDays(meeting.date, direction * step);
      if (direction < 0 && date < now.today) break;
      if (fits(date)) {
        options.push({ date, startMin, endMin });
        break;
      }
    }
  }
  return options;
}

/**
 * The meetings still to come that fall on a holiday, in order, leaving out
 * those the user chose to keep, each with times it could move to.
 */
export function meetingsOnHolidays(
  view: {
    meetings: Meeting[];
    holidays: Holiday[];
    blocks: Block[];
    lookAheadUntil: string;
    kept: string[];
    workingDays?: number[];
  },
  now: { today: string; minute: number },
): OnHoliday[] {
  const seen = new Set<string>();
  return view.meetings
    .filter((m) => m.date > now.today || (m.date === now.today && m.endMin > now.minute))
    .filter((m) => !view.kept.includes(keptKey(m)))
    .sort((a, b) => (a.date === b.date ? a.startMin - b.startMin : a.date < b.date ? -1 : 1))
    .flatMap((meeting) => {
      const on = holidaysOn(meeting.date, view.holidays);
      // The same meeting can be in two calendars that are both switched on.
      const twin = `${meeting.date}|${meeting.startMin}|${meeting.title}`;
      if (on.length === 0 || seen.has(twin)) return [];
      seen.add(twin);
      return [
        {
          meeting,
          names: on.map((h) => h.name),
          calendars: [...new Set(view.holidays.filter((h) => h.date === meeting.date).map((h) => h.calendar))],
          options: suggestTimes(meeting, view, now, view.lookAheadUntil),
        },
      ];
    });
}
