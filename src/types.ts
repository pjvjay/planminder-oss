// The shapes the Rust side sends and accepts (src-tauri/src/model.rs and engine.rs).

export type Status = "planned" | "active" | "done" | "skipped" | "missed";

/** A prepared item in the right-hand pane, e.g. "Workout, 3 times a week". */
export interface Activity {
  id: string;
  name: string;
  emoji: string;
  color: string;
  defaultMinutes: number;
  /** Times a week it should be planned; 0 means no target. */
  weeklyTarget: number;
  /** Starts without ringing; a notification is posted instead. */
  muted: boolean;
  note: string;
  /** Where it usually happens: an address or a place name. */
  location: string;
}

/** One entry in a day's timetable. With an activityId it follows that item. */
export interface Block {
  id: string;
  date: string;
  startMin: number;
  endMin: number;
  activityId: string | null;
  title: string;
  emoji: string;
  color: string;
  muted: boolean;
  note: string;
  status: Status;
  ringCount: number;
  nextRingAt: number | null;
  /** Set on a block filled in from a calendar: the calendar's key and the event's id. */
  sourceCalendar: string | null;
  sourceEvent: string | null;
  /** The meeting link of a calendar event, if it has one. */
  joinUrl: string | null;
  /** Where it happens. Empty on an item's block means "where the item usually happens". */
  location: string;
  /** Travel time the user decided: null undecided, 0 none needed, n leave n minutes early. */
  travelMin: number | null;
}

export type TravelMode = "driving" | "walking" | "transit";

/** Getting to one block from where the user was before it. */
export interface Leg {
  blockId: string;
  date: string;
  from: string;
  to: string;
  /** The block before it, or null when the trip starts from home. */
  fromBlockId: string | null;
  /** Minutes between the block before and this one; null from home. */
  gapMin: number | null;
  /** known: there is a time. pending: being looked up. unknown: a place was not found. off: lookups are off. */
  lookup: "known" | "pending" | "unknown" | "off";
  estimateMin: number | null;
  estimateSource: "maps" | "manual" | null;
  estimateDetail: string;
  travelMin: number | null;
}

export type Provider = "google" | "microsoft";

/** One calendar of a signed-in account, and how its events are filled in. */
export interface CalendarSource {
  key: string;
  provider: Provider;
  calendarId: string;
  name: string;
  color: string;
  enabled: boolean;
  /** Its events ring when they start; otherwise they start quietly. */
  ring: boolean;
}

export interface Account {
  provider: Provider;
  email: string;
  connectedAt: number;
  lastSyncAt: number | null;
  lastError: string | null;
}

export interface Settings {
  /** The first-run choice of starter items has been made. */
  setUp: boolean;
  ringLeadMin: number;
  ringSeconds: number;
  reRingMin: number;
  maxRings: number;
  sound: boolean;
  quietHours: boolean;
  /** Minutes after midnight; the range may run past midnight. */
  quietStartMin: number;
  quietEndMin: number;
  /** 0 = Sunday, 1 = Monday. */
  weekStartsOn: number;
  /** Working days, 0 = Sunday to 6 = Saturday. */
  workingDays: number[];
  /** The calendar feature: sign-in, filling meetings in, syncing. */
  calendarSync: boolean;
  /** Days, from today, that calendar events are filled in for. */
  fillDays: number;
  /** How often calendars are read again, in minutes. */
  syncEveryMin: number;
  /** The user's own app registrations. IDs are not secrets. */
  googleClientId: string;
  microsoftClientId: string;
  microsoftTenant: string;
  /** Point out meetings that fall on a public holiday. */
  holidayCheck: boolean;
  /** Days ahead that holidays and meetings are read for that. */
  lookAheadDays: number;
  /** Meetings on a holiday the user keeps, as `<calendar key>|<event id>`. */
  keptOnHolidays: string[];
  /** The travel feature: places, suggested travel time, "time to leave". */
  travel: boolean;
  /** Where the day usually starts, as an address. */
  home: string;
  travelMode: TravelMode;
  /** Look travel times up with Apple's maps service. */
  travelLookup: boolean;
  /** While a block is in progress, show it as the user's Buzz status. */
  buzz: boolean;
  /** Show the block's name in that status; otherwise it says "Busy". */
  buzzNames: boolean;
  /** When a block rings, reminderbot (PlanMinder's Buzz identity) sends the user a direct message. */
  buzzAlerts: boolean;
  /** That identity's public key (hex), once it was made. Set by the app. */
  buzzBotPubkey: string;
}

export interface RuntimeView {
  now: number;
  today: string;
  currentBlockId: string | null;
  /** The pause switch. */
  pausedUntil: number | null;
  quietNow: boolean;
  /** Travel times can be looked up in this build (macOS with the helper). */
  mapsSupported: boolean;
  /** The `buzz` command is installed. */
  buzzCli: boolean;
  /** What the Buzz status says now, as PlanMinder set it. */
  buzzShowing: string | null;
  /** Why the Buzz status could not be set last time. */
  buzzProblem: string | null;
  /** reminderbot's public key as an npub, once it was made. */
  buzzBotNpub: string | null;
  /** When the last Buzz alert went out (epoch seconds), and why the last one failed. */
  buzzAlertSentAt: number | null;
  buzzAlertProblem: string | null;
  /** A sign-in that is waiting for the user in the browser. */
  signingIn: Provider | null;
  /** Why the last sign-in did not work: [service, reason]. */
  signInError: [Provider, string] | null;
  syncing: boolean;
  /** The Google client secret is in the keychain. */
  googleSecret: boolean;
}

/** One day of a public holiday, from a holiday calendar. */
export interface Holiday {
  /** The key of the calendar it came from. */
  calendar: string;
  date: string;
  name: string;
}

/** A timed event of the coming weeks, checked against the holidays. */
export interface Meeting {
  calendar: string;
  eventId: string;
  title: string;
  date: string;
  startMin: number;
  endMin: number;
  /** The event on its calendar's web page, where it can be moved. */
  link: string | null;
  /** Someone else who organizes it, and would have to move it. */
  organizer: string | null;
}

/** Whether PlanMinder opens when the user logs in (macOS). */
export interface LoginItem {
  on: boolean;
  /** The switch can be used on this computer and this copy of the app. */
  available: boolean;
  /** Why it cannot be used, or what is unusual. */
  note: string | null;
}

export interface AppView {
  activities: Activity[];
  blocks: Block[];
  settings: Settings;
  calendars: CalendarSource[];
  accounts: Account[];
  legs: Leg[];
  /** Holidays of the coming weeks, from calendars that are switched on. */
  holidays: Holiday[];
  /** Meetings of the coming weeks, further ahead than the timetable is filled. */
  meetings: Meeting[];
  /** The last day holidays and meetings are read for. */
  lookAheadUntil: string;
  /** Keys of the calendars that are holiday calendars. */
  holidayCalendars: string[];
  runtime: RuntimeView;
}

/** reminderbot, the Buzz identity PlanMinder alerts with. */
export interface BuzzBot {
  pubkey: string;
  npub: string;
}

export type RingKind = "start" | "test";

export interface RingView {
  id: number;
  kind: RingKind;
  blockId: string | null;
  title: string;
  emoji: string;
  color: string;
  startAt: number | null;
  endAt: number | null;
  note: string;
  until: number;
  sound: boolean;
  /** For a calendar block with a meeting link: the site it goes to. */
  joinHost: string | null;
  /** Set when the ring means "time to leave": minutes of travel before the start. */
  travelMin: number | null;
  place: string | null;
}

export type RingResponse =
  | { kind: "answer" }
  | { kind: "decline" }
  | { kind: "late"; minutes: number }
  | { kind: "dismiss" };

export type BlockAction = "start" | "done" | "skip" | "reset";
