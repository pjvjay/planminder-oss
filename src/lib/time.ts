// Dates are local `YYYY-MM-DD` keys and times are minutes after local midnight,
// the same as on the Rust side.

export const DAY_MINUTES = 24 * 60;

const pad = (n: number) => String(n).padStart(2, "0");

export function toDateKey(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Local noon of that day; noon keeps day arithmetic clear of clock changes. */
export function fromDateKey(key: string): Date {
  const [year, month, day] = key.split("-").map(Number);
  return new Date(year, month - 1, day, 12);
}

export function addDays(key: string, days: number): string {
  const date = fromDateKey(key);
  date.setDate(date.getDate() + days);
  return toDateKey(date);
}

/** The seven days of the week that holds `key`. `weekStartsOn`: 0 Sunday, 1 Monday. */
export function weekDays(key: string, weekStartsOn: number): string[] {
  const weekday = fromDateKey(key).getDay();
  const back = (weekday - weekStartsOn + 7) % 7;
  const first = addDays(key, -back);
  return Array.from({ length: 7 }, (_, i) => addDays(first, i));
}

export function minutesNow(now = new Date()): number {
  return now.getHours() * 60 + now.getMinutes();
}

const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

/** "9:00 AM" or "09:00", as the system's region prefers. */
export function formatMinutes(minutes: number): string {
  const m = ((minutes % DAY_MINUTES) + DAY_MINUTES) % DAY_MINUTES;
  return clock.format(new Date(2000, 0, 1, Math.floor(m / 60), m % 60));
}

export function formatRange(startMin: number, endMin: number): string {
  return `${formatMinutes(startMin)} – ${formatMinutes(endMin)}`;
}

export function formatEpoch(seconds: number): string {
  return clock.format(new Date(seconds * 1000));
}

export function formatDuration(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  if (h === 0) return `${m} min`;
  return m === 0 ? `${h} h` : `${h} h ${m} min`;
}

/**
 * "Tuesday 24 November" (long), "Tue 24" (short) or "Tue 24 Nov" (medium), as
 * the system's region writes them. Medium adds the year when it is not this
 * year's.
 */
export function formatDay(key: string, style: "long" | "short" | "medium" = "long", now = new Date()): string {
  const date = fromDateKey(key);
  const year = style === "medium" && date.getFullYear() !== now.getFullYear() ? { year: "numeric" as const } : {};
  const options: Intl.DateTimeFormatOptions =
    style === "long"
      ? { weekday: "long", day: "numeric", month: "long", ...year }
      : style === "medium"
        ? { weekday: "short", day: "numeric", month: "short", ...year }
        : { weekday: "short", day: "numeric" };
  return new Intl.DateTimeFormat(undefined, options).format(date);
}

/** Minutes for an `<input type="time">` value, or null if it is not a time. */
export function parseTimeInput(value: string): number | null {
  const match = /^(\d{1,2}):(\d{2})$/.exec(value.trim());
  if (!match) return null;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (hours > 24 || minutes > 59 || (hours === 24 && minutes > 0)) return null;
  return hours * 60 + minutes;
}

export function toTimeInput(minutes: number): string {
  const m = Math.min(Math.max(minutes, 0), DAY_MINUTES - 1);
  return `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;
}

/**
 * The day to show once "today" has moved on (midnight passed while the app was
 * open): a planner that showed the old today moves on with it; one showing
 * another day stays where the user put it.
 */
export function followToday(shown: string, previousToday: string | null, today: string): string {
  return previousToday !== null && shown === previousToday && today !== previousToday ? today : shown;
}
