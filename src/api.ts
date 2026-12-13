// Everything the windows ask of the Rust side goes through `api`.
//
// Inside the app the calls go to the commands in src-tauri/src/main.rs.
// Opened in a plain browser (`pnpm dev`), a small stand-in keeps the plan in
// memory so the screens can be worked on; it does not ring.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Account,
  Activity,
  AppView,
  Block,
  BlockAction,
  BuzzBot,
  CalendarSource,
  Holiday,
  Leg,
  Meeting,
  Provider,
  RingResponse,
  RingView,
  Settings,
  LoginItem,
} from "./types";
import { locationOf, realPlace } from "./lib/plan";
import { addDays, minutesNow, toDateKey } from "./lib/time";

export interface Api {
  getState(): Promise<AppView>;
  saveActivity(activity: Activity): Promise<void>;
  deleteActivity(id: string): Promise<void>;
  saveBlock(block: Block): Promise<void>;
  deleteBlock(id: string): Promise<void>;
  blockAction(id: string, action: BlockAction): Promise<void>;
  saveSettings(settings: Settings): Promise<void>;
  /** The first run's choice of starter items (possibly none). */
  finishSetup(activities: Activity[]): Promise<void>;
  getRing(): Promise<RingView | null>;
  ringResponse(ringId: number, response: RingResponse): Promise<void>;
  testRing(): Promise<void>;
  /** The pause switch: no rings for `minutes`; 0 resumes. */
  pauseAll(minutes: number): Promise<void>;
  beep(): Promise<void>;
  /** Tells the log that the ring window is up and whether its sound started. */
  ringReady(sound: string): Promise<void>;
  showPlanner(): Promise<void>;
  /** Whether PlanMinder opens at login; switching takes effect at once, not with the Settings' Save. */
  getLoginItem(): Promise<LoginItem>;
  setLoginItem(on: boolean): Promise<LoginItem>;
  /**
   * Starts a sign-in in the browser with the user's own app registration.
   * It returns at once; `runtime.signingIn` and the accounts say how it went.
   */
  connectAccount(provider: Provider, clientId: string, tenant?: string): Promise<void>;
  disconnectAccount(provider: Provider): Promise<void>;
  saveCalendar(key: string, enabled: boolean, ring: boolean): Promise<void>;
  syncCalendars(): Promise<void>;
  /** Opens a calendar block's meeting link in the browser. */
  openJoin(blockId: string): Promise<void>;
  /** Opens a meeting on its calendar's web page, to move it there. */
  openEvent(calendar: string, eventId: string): Promise<void>;
  /** Stops pointing out a meeting on a holiday. */
  keepOnHoliday(calendar: string, eventId: string): Promise<void>;
  /**
   * The decision on travel time for a block: leave `minutes` early, 0 for
   * "no travel needed", null to go back to undecided.
   */
  setTravel(blockId: string, minutes: number | null): Promise<void>;
  /** reminderbot, the Buzz identity for alerts, made the first time it is asked for. */
  buzzBotIdentity(): Promise<BuzzBot>;
  /** Sends a Buzz alert now, to check the setup. */
  buzzTestAlert(): Promise<void>;
  /** Both return a function that stops listening. */
  onStateChanged(handler: () => void): () => void;
  onRingChanged(handler: (ring: RingView) => void): () => void;
}

export const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function subscribe<T>(event: string, handler: (payload: T) => void): () => void {
  let stopped = false;
  let unlisten: (() => void) | undefined;
  void listen<T>(event, (e) => handler(e.payload)).then((stop) => {
    if (stopped) stop();
    else unlisten = stop;
  });
  return () => {
    stopped = true;
    unlisten?.();
  };
}

const appApi: Api = {
  getState: () => invoke("get_state"),
  saveActivity: (activity) => invoke("save_activity", { activity }),
  deleteActivity: (id) => invoke("delete_activity", { id }),
  saveBlock: (block) => invoke("save_block", { block }),
  deleteBlock: (id) => invoke("delete_block", { id }),
  blockAction: (id, action) => invoke("block_action", { id, action }),
  saveSettings: (settings) => invoke("save_settings", { settings }),
  finishSetup: (activities) => invoke("finish_setup", { activities }),
  getRing: () => invoke("get_ring"),
  ringResponse: (ringId, response) => invoke("ring_response", { ringId, response }),
  testRing: () => invoke("test_ring"),
  pauseAll: (minutes) => invoke("pause_all", { minutes }),
  beep: () => invoke("beep"),
  ringReady: (sound) => invoke("ring_ready", { sound }),
  showPlanner: () => invoke("show_planner"),
  getLoginItem: () => invoke("get_login_item"),
  setLoginItem: (on) => invoke("set_login_item", { on }),
  connectAccount: (provider, clientId, tenant) => invoke("connect_account", { provider, clientId, tenant }),
  disconnectAccount: (provider) => invoke("disconnect_account", { provider }),
  saveCalendar: (key, enabled, ring) => invoke("save_calendar", { key, enabled, ring }),
  syncCalendars: () => invoke("sync_calendars"),
  openJoin: (blockId) => invoke("open_join", { blockId }),
  openEvent: (calendar, eventId) => invoke("open_event", { calendar, eventId }),
  keepOnHoliday: (calendar, eventId) => invoke("keep_on_holiday", { calendar, eventId }),
  setTravel: (blockId, minutes) => invoke("set_travel", { blockId, minutes }),
  buzzBotIdentity: () => invoke("buzz_bot_identity"),
  buzzTestAlert: () => invoke("buzz_test_alert"),
  onStateChanged: (handler) => subscribe<null>("state-changed", () => handler()),
  onRingChanged: (handler) => subscribe<RingView>("ring-changed", handler),
};

// ---------------------------------------------------------------------------
// Browser stand-in
// ---------------------------------------------------------------------------

function previewApi(): Api {
  const params = new URLSearchParams(window.location.search);
  let activities: Activity[] = [];
  let blocks: Block[] = [];
  let loginItem: LoginItem = { on: false, available: true, note: null };
  let settings: Settings = {
    // "?ready" skips the first-run choice of starter items.
    setUp: params.has("ready"),
    ringLeadMin: 0,
    ringSeconds: 45,
    reRingMin: 2,
    maxRings: 3,
    sound: true,
    quietHours: false,
    quietStartMin: 22 * 60,
    quietEndMin: 7 * 60,
    weekStartsOn: 1,
    workingDays: [1, 2, 3, 4, 5],
    calendarSync: true,
    fillDays: 14,
    syncEveryMin: 10,
    googleClientId: "",
    microsoftClientId: "",
    microsoftTenant: "common",
    holidayCheck: true,
    lookAheadDays: 60,
    keptOnHolidays: [],
    travel: true,
    home: "",
    travelMode: "driving",
    travelLookup: true,
    buzz: false,
    buzzNames: true,
    buzzAlerts: false,
    buzzBotPubkey: "",
  };
  let calendars: CalendarSource[] = [];
  let holidays: Holiday[] = [];
  let meetings: Meeting[] = [];
  let accounts: Account[] = [];
  let pausedUntil: number | null = null;
  const listeners = new Set<() => void>();
  const changed = () => listeners.forEach((handler) => handler());

  // A pretend sign-in, so the calendar screens can be looked at in a browser.
  const sampleCalendars = (provider: Provider) => {
    const today = toDateKey(new Date());
    const [prefix, color, host] =
      provider === "google"
        ? ["google", "#4285f4", "https://meet.google.com/abc-defg-hij"]
        : ["microsoft", "#0078d4", "https://teams.microsoft.com/l/meetup-join/1"];
    const key = `${prefix}:main`;
    calendars = [
      ...calendars.filter((c) => c.provider !== provider),
      { key, provider, calendarId: "main", name: "Calendar", color, enabled: true, ring: true },
      { key: `${prefix}:team`, provider, calendarId: "team", name: "Team", color: "#868e96", enabled: false, ring: true },
      { key: `${prefix}:holidays`, provider, calendarId: "holidays", name: "Public holidays", color: "#a5d8ff", enabled: true, ring: true },
    ];
    accounts = [
      ...accounts.filter((a) => a.provider !== provider),
      { provider, email: `you@${prefix}.example`, connectedAt: Date.now() / 1000, lastSyncAt: Date.now() / 1000, lastError: null },
    ];
    const start = Math.min(Math.ceil((minutesNow() + 20) / 30) * 30, 22 * 60);
    const meeting = (id: string, title: string, startMin: number, endMin: number, location = ""): Block => ({
      id: `cal:${key}:${id}`,
      date: today,
      startMin,
      endMin,
      activityId: null,
      title,
      emoji: "📅",
      color,
      muted: false,
      note: "",
      status: "planned",
      ringCount: 0,
      nextRingAt: null,
      sourceCalendar: key,
      sourceEvent: id,
      joinUrl: host,
      location,
      travelMin: null,
    });
    blocks = [
      ...blocks.filter((b) => b.sourceCalendar !== key),
      meeting("standup", "Standup", start, start + 30),
      meeting("review", "Customer call", start + 15, start + 60, "Head office, 1 Market St"),
    ];
    // A holiday nine days from now, and meetings on it, to see the holiday check.
    const day = addDays(today, 9);
    holidays = [
      ...holidays.filter((h) => !h.calendar.startsWith(prefix)),
      { calendar: `${prefix}:holidays`, date: day, name: "Sample holiday" },
    ];
    const item = (eventId: string, title: string, date: string, startMin: number, endMin: number, organizer: string | null = null): Meeting => ({
      calendar: key,
      eventId,
      title,
      date,
      startMin,
      endMin,
      link: `https://calendar.example/event/${eventId}`,
      organizer,
    });
    meetings = [
      ...meetings.filter((m) => !m.calendar.startsWith(prefix)),
      item("monthly", "Monthly review", day, 11 * 60, 12 * 60),
      item("sync", "Team sync", addDays(day, -1), 11 * 60 + 30, 12 * 60, "Alex Chen"),
      item("board", "Board update", day, 15 * 60, 15 * 60 + 30, "Alex Chen"),
    ];
  };

  // Pretend travel times, so the suggestions can be looked at in a browser.
  const legs = (): Leg[] => {
    if (!settings.travel) return [];
    const result: Leg[] = [];
    const inOrder = blocks
      .filter((b) => b.status !== "skipped")
      .sort((a, b) => a.date.localeCompare(b.date) || a.startMin - b.startMin || a.endMin - b.endMin);
    const home = realPlace(settings.home);
    let date = "";
    let before: { place: string; block: Block } | null = null;
    for (const block of inOrder) {
      if (block.date !== date) {
        date = block.date;
        before = null;
      }
      const place = realPlace(locationOf(block, activities));
      if (!place) continue;
      const from: string | null = before ? before.place : home;
      if (from && from.toLowerCase() !== place.toLowerCase()) {
        const minutes = 8 + ((from.length * 7 + place.length * 13) % 30);
        const known = settings.travelLookup;
        result.push({
          blockId: block.id,
          date: block.date,
          from,
          to: place,
          fromBlockId: before ? before.block.id : null,
          gapMin: before ? block.startMin - before.block.endMin : null,
          lookup: known ? "known" : "off",
          estimateMin: known ? minutes : null,
          estimateSource: known ? "maps" : null,
          estimateDetail: known ? `${Math.round(minutes * 0.6)} km` : "",
          travelMin: block.travelMin,
        });
      }
      before = { place, block };
    }
    return result;
  };

  // "?ring=start|meeting|leave|test" shows that ring in ring.html.
  const sample = params.get("ring");
  const now = Math.floor(Date.now() / 1000);
  const sampleRing: RingView | null = sample
    ? {
        id: 1,
        kind: sample === "test" ? "test" : "start",
        blockId: "sample",
        title: sample === "meeting" ? "Planning" : "Workout",
        emoji: sample === "meeting" ? "📅" : "🏋️",
        color: sample === "meeting" ? "#0078d4" : "#e8590c",
        startAt: sample === "leave" ? now + 25 * 60 : now,
        endAt: sample === "leave" ? now + 85 * 60 : now + 3600,
        note: sample === "start" ? "Bring the gym bag and a water bottle." : "",
        until: now + 45,
        sound: false,
        joinHost: sample === "meeting" ? "teams.microsoft.com" : null,
        travelMin: sample === "leave" ? 25 : null,
        place: sample === "leave" ? "City Gym, 5 Main St" : null,
      }
    : null;

  return {
    async getState() {
      const today = toDateKey(new Date());
      const minute = minutesNow();
      const current = blocks.find((b) => b.date === today && b.startMin <= minute && minute < b.endMin);
      const on = (key: string) => calendars.some((c) => c.key === key && c.enabled);
      const holidayView = settings.calendarSync && settings.holidayCheck;
      const readAhead = settings.holidayCheck ? Math.max(settings.lookAheadDays, settings.fillDays) : settings.fillDays;
      return {
        activities,
        blocks,
        settings,
        calendars,
        accounts,
        legs: legs(),
        holidays: holidayView ? holidays.filter((h) => on(h.calendar)) : [],
        meetings: holidayView ? meetings.filter((m) => on(m.calendar)) : [],
        lookAheadUntil: addDays(today, readAhead - 1),
        holidayCalendars: calendars.filter((c) => c.name.toLowerCase().includes("holiday")).map((c) => c.key),
        runtime: {
          now: Math.floor(Date.now() / 1000),
          today,
          currentBlockId: current?.id ?? null,
          pausedUntil,
          quietNow: false,
          mapsSupported: false,
          buzzCli: false,
          buzzShowing: null,
          buzzProblem: settings.buzz ? "The buzz command only runs inside the PlanMinder app." : null,
          buzzBotNpub: settings.buzzBotPubkey ? "npub1sampleonlyinthebrowserpreview0000000000000000000000000000" : null,
          buzzAlertSentAt: null,
          buzzAlertProblem: null,
          signingIn: null,
          signInError: null,
          syncing: false,
          googleSecret: false,
        },
      };
    },
    async saveActivity(activity) {
      if (!activity.name.trim()) throw "Give the item a name.";
      activities = activities.some((a) => a.id === activity.id)
        ? activities.map((a) => (a.id === activity.id ? activity : a))
        : [...activities, activity];
      changed();
    },
    async deleteActivity(id) {
      const gone = activities.find((a) => a.id === id);
      activities = activities.filter((a) => a.id !== id);
      blocks = blocks.map((b) =>
        b.activityId === id && gone ? { ...b, activityId: null, title: gone.name, emoji: gone.emoji, color: gone.color } : b,
      );
      changed();
    },
    async saveBlock(block) {
      const clash = blocks.find(
        (o) =>
          o.id !== block.id &&
          !o.sourceCalendar &&
          o.date === block.date &&
          o.startMin < block.endMin &&
          block.startMin < o.endMin,
      );
      if (clash) throw "That time overlaps another block.";
      blocks = blocks.some((b) => b.id === block.id)
        ? blocks.map((b) => (b.id === block.id ? block : b))
        : [...blocks, block];
      changed();
    },
    async deleteBlock(id) {
      blocks = blocks.filter((b) => b.id !== id);
      changed();
    },
    async blockAction(id, action) {
      const status = { start: "active", done: "done", skip: "skipped", reset: "planned" } as const;
      blocks = blocks.map((b) => (b.id === id ? { ...b, status: status[action] } : b));
      changed();
    },
    async saveSettings(next) {
      if (settings.calendarSync && !next.calendarSync) blocks = blocks.filter((b) => !b.sourceCalendar);
      settings = next;
      changed();
    },
    async finishSetup(chosen) {
      activities = [...activities, ...chosen];
      settings = { ...settings, setUp: true };
      changed();
    },
    async getRing() {
      return sampleRing;
    },
    async ringResponse() {},
    async testRing() {},
    async pauseAll(minutes) {
      pausedUntil = minutes > 0 ? Math.floor(Date.now() / 1000) + minutes * 60 : null;
      changed();
    },
    async beep() {},
    async ringReady() {},
    async showPlanner() {},
    async getLoginItem() {
      return { ...loginItem };
    },
    async setLoginItem(on) {
      loginItem = { ...loginItem, on };
      return { ...loginItem };
    },
    async connectAccount(provider, clientId) {
      if (!clientId.trim()) throw `Enter the ${provider === "google" ? "Google" : "Microsoft 365"} client ID first.`;
      sampleCalendars(provider);
      changed();
    },
    async disconnectAccount(provider) {
      const keys = calendars.filter((c) => c.provider === provider).map((c) => c.key);
      calendars = calendars.filter((c) => c.provider !== provider);
      accounts = accounts.filter((a) => a.provider !== provider);
      blocks = blocks.filter((b) => !b.sourceCalendar || !keys.includes(b.sourceCalendar));
      changed();
    },
    async saveCalendar(key, enabled, ring) {
      calendars = calendars.map((c) => (c.key === key ? { ...c, enabled, ring } : c));
      if (!enabled) blocks = blocks.filter((b) => b.sourceCalendar !== key);
      blocks = blocks.map((b) => (b.sourceCalendar === key ? { ...b, muted: !ring } : b));
      changed();
    },
    async syncCalendars() {},
    async openJoin() {},
    async openEvent() {},
    async keepOnHoliday(calendar, eventId) {
      settings = { ...settings, keptOnHolidays: [...settings.keptOnHolidays, `${calendar}|${eventId}`] };
      changed();
    },
    async setTravel(blockId, minutes) {
      blocks = blocks.map((b) => (b.id === blockId ? { ...b, travelMin: minutes } : b));
      changed();
    },
    async buzzBotIdentity() {
      // Made up: a real key is only made inside the app.
      const pubkey = "0".repeat(63) + "1";
      settings = { ...settings, buzzBotPubkey: pubkey };
      changed();
      return { pubkey, npub: "npub1sampleonlyinthebrowserpreview0000000000000000000000000000" };
    },
    async buzzTestAlert() {
      throw "Buzz alerts are only sent from inside the PlanMinder app.";
    },
    onStateChanged(handler) {
      listeners.add(handler);
      return () => listeners.delete(handler);
    },
    onRingChanged() {
      return () => {};
    },
  };
}

export const api: Api = inApp ? appApi : previewApi();

/** Errors from the Rust side are plain strings. */
export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}
