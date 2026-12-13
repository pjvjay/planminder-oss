import { useEffect, useState } from "react";
import { api, errorText } from "../api";
import { formatEpoch, parseTimeInput, toTimeInput } from "../lib/time";
import type { AppView, BuzzBot, LoginItem, Settings } from "../types";
import { CalendarSettings } from "./CalendarSettings";
import { Modal } from "./Dialogs";

/** The names of the days in this computer's language, 0 = Sunday. */
const DAY_NAMES = Array.from({ length: 7 }, (_, day) =>
  // 1 February 2026 is a Sunday.
  new Intl.DateTimeFormat(undefined, { weekday: "short" }).format(new Date(2026, 1, 1 + day, 12)),
);

/** What the user runs once, in their own Terminal, so the buzz command may act for them. */
const PAIR_BUZZ = "buzz auth desktop pair";

/** A switch for one part of PlanMinder, with what it does. */
function Feature(props: { checked: boolean; disabled?: boolean; title: string; help: string; onChange: (on: boolean) => void }) {
  return (
    <label className="check feature">
      <input
        type="checkbox"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(event) => props.onChange(event.target.checked)}
      />
      <span>
        {props.title}
        <span className="help">{props.help}</span>
      </span>
    </label>
  );
}

/**
 * Opening PlanMinder at login. It is not one of the saved settings: it is the
 * Mac's own login list, so it changes at once and needs no Save.
 */
function OpenAtLogin() {
  const [item, setItem] = useState<LoginItem | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let current = true;
    api.getLoginItem().then(
      (found) => current && setItem(found),
      (e) => current && setProblem(String(e)),
    );
    return () => {
      current = false;
    };
  }, []);

  const change = async (on: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      setItem(await api.setLoginItem(on));
    } catch (e) {
      setProblem(String(e));
    }
    setBusy(false);
  };

  return (
    <>
      <Feature
        checked={item?.on ?? false}
        disabled={!item?.available || busy}
        title="Open PlanMinder when you log in"
        help="PlanMinder can only ring while it is running. This changes at once, without Save. macOS may show a notice that a login item was added; you can also see it under System Settings → General → Login Items."
        onChange={(on) => void change(on)}
      />
      {item?.note && <p className="help">{item.note}</p>}
      {problem && <p className="problem">{problem}</p>}
    </>
  );
}

export function SettingsDialog(props: {
  view: AppView;
  onClose: () => void;
  /** Saves the settings and says whether they were taken. */
  onSave: (settings: Settings) => Promise<boolean>;
  onRefresh: () => Promise<void>;
}) {
  const { runtime } = props.view;
  const [draft, setDraft] = useState<Settings>(props.view.settings);
  const [copied, setCopied] = useState<string | null>(null);
  const [bot, setBot] = useState<BuzzBot | null>(null);
  const [alertNote, setAlertNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [alertBusy, setAlertBusy] = useState(false);

  const copy = async (what: string) => {
    try {
      await navigator.clipboard.writeText(what);
      setCopied(what);
      window.setTimeout(() => setCopied(null), 2000);
    } catch {
      setCopied(null);
    }
  };

  const makeBot = async () => {
    setAlertNote(null);
    try {
      setBot(await api.buzzBotIdentity());
      await props.onRefresh();
    } catch (error) {
      setAlertNote({ ok: false, text: errorText(error) });
    }
  };

  const testAlert = async () => {
    setAlertBusy(true);
    setAlertNote(null);
    try {
      await api.buzzTestAlert();
      setAlertNote({ ok: true, text: "Sent. Buzz should alert you with a message from reminderbot." });
    } catch (error) {
      setAlertNote({ ok: false, text: errorText(error) });
    }
    setAlertBusy(false);
    await props.onRefresh();
  };

  // The identity, once made: from this session, or from the settings.
  const botNpub = bot?.npub ?? runtime.buzzBotNpub;
  const botHex = bot?.pubkey ?? (props.view.settings.buzzBotPubkey || null);

  const set = (patch: Partial<Settings>) => setDraft({ ...draft, ...patch });
  const number = (value: string, fallback: number) =>
    Number.isFinite(Number(value)) && value !== "" ? Number(value) : fallback;

  const save = async () => {
    // The registration IDs are saved by the Connect buttons, kept meetings by
    // "Keep it", and the Buzz identity by its own button, not by this form:
    // the copies this form opened with must not overwrite them.
    const { googleClientId, microsoftClientId, microsoftTenant, keptOnHolidays, buzzBotPubkey } = props.view.settings;
    const next = { ...draft, googleClientId, microsoftClientId, microsoftTenant, keptOnHolidays, buzzBotPubkey: bot?.pubkey ?? buzzBotPubkey };
    // If the settings are refused the dialog stays open with what was typed; the error is shown.
    if (await props.onSave(next)) {
      props.onClose();
    }
  };

  // The days in the order of the week as the user has it.
  const days = Array.from({ length: 7 }, (_, i) => (draft.weekStartsOn + i) % 7);
  const toggleDay = (day: number, on: boolean) =>
    set({ workingDays: on ? [...draft.workingDays, day].sort() : draft.workingDays.filter((d) => d !== day) });

  return (
    <Modal title="Settings" onClose={props.onClose} wide>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <h3>Features</h3>
        <p className="help">The planner and its rings are always on. Switch on what else you want.</p>
        <Feature
          checked={draft.calendarSync}
          title="Calendars"
          help="Sign in to Google or Microsoft 365, and your meetings are filled into the timetable and ring like any block."
          onChange={(calendarSync) => set({ calendarSync })}
        />
        <Feature
          checked={draft.calendarSync && draft.holidayCheck}
          disabled={!draft.calendarSync}
          title="Meetings on holidays"
          help="Points out meetings that fall on a public holiday in your calendars, and suggests free times to move them to."
          onChange={(holidayCheck) => set({ holidayCheck })}
        />
        <Feature
          checked={draft.travel}
          title="Places and travel time"
          help="Items and blocks get a place. When two blocks in a row are at different places, PlanMinder suggests travel time and rings early, as “Time to leave”."
          onChange={(travel) => set({ travel })}
        />
        <Feature
          checked={draft.buzz}
          title="Buzz status"
          help="While a block is in progress, your Buzz status shows it, such as “🏋️ Workout until 18:00”, and clears at its end. Everyone in your Buzz community can see it."
          onChange={(buzz) => set({ buzz })}
        />
        <Feature
          checked={draft.buzzAlerts}
          title="Buzz alerts"
          help="When a block rings, reminderbot sends you a direct message in Buzz, so Buzz alerts you on your computer and phone. Only you get it."
          onChange={(buzzAlerts) => set({ buzzAlerts })}
        />

        <h3>Ringing</h3>
        <div className="row">
          <label className="field">
            <span className="label">Ring before the start (minutes)</span>
            <input type="number" min={0} max={30} value={draft.ringLeadMin} onChange={(e) => set({ ringLeadMin: number(e.target.value, 0) })} />
            <span className="help">0 rings exactly when a block starts.</span>
          </label>
          <label className="field">
            <span className="label">Ring for (seconds)</span>
            <input type="number" min={10} max={300} value={draft.ringSeconds} onChange={(e) => set({ ringSeconds: number(e.target.value, 45) })} />
            <span className="help">Then it stops by itself.</span>
          </label>
        </div>
        <div className="row">
          <label className="field">
            <span className="label">If unanswered, ring again after (minutes)</span>
            <input type="number" min={1} max={30} value={draft.reRingMin} onChange={(e) => set({ reRingMin: number(e.target.value, 2) })} />
          </label>
          <label className="field">
            <span className="label">Rings before a block counts as missed</span>
            <input type="number" min={1} max={10} value={draft.maxRings} onChange={(e) => set({ maxRings: number(e.target.value, 3) })} />
          </label>
        </div>
        <div className="row center">
          <label className="check">
            <input type="checkbox" checked={draft.sound} onChange={(e) => set({ sound: e.target.checked })} />
            <span>Play a ringtone</span>
          </label>
          <button type="button" className="ghost-button" onClick={() => void api.testRing()}>
            Test ring
          </button>
        </div>
        <label className="check">
          <input type="checkbox" checked={draft.quietHours} onChange={(e) => set({ quietHours: e.target.checked })} />
          <span>
            Quiet hours: nothing rings
            <span className="help">
              A block that starts in quiet hours begins without a ring, and a notification says so. macOS holds
              notifications back by itself while a Focus such as Do Not Disturb is on.
            </span>
          </span>
        </label>
        {draft.quietHours && (
          <div className="row">
            <label className="field">
              <span className="label">From</span>
              <input
                type="time"
                value={toTimeInput(draft.quietStartMin)}
                onChange={(e) => set({ quietStartMin: parseTimeInput(e.target.value) ?? draft.quietStartMin })}
              />
            </label>
            <label className="field">
              <span className="label">Until</span>
              <input
                type="time"
                value={toTimeInput(draft.quietEndMin)}
                onChange={(e) => set({ quietEndMin: parseTimeInput(e.target.value) ?? draft.quietEndMin })}
              />
            </label>
          </div>
        )}

        <h3>Starting</h3>
        <OpenAtLogin />

        <h3>Week</h3>
        <label className="field narrow-select">
          <span className="label">The week starts on</span>
          <select value={draft.weekStartsOn} onChange={(e) => set({ weekStartsOn: Number(e.target.value) })}>
            <option value={1}>Monday</option>
            <option value={0}>Sunday</option>
          </select>
        </label>
        <div className="field">
          <span className="label">Working days</span>
          <div className="day-picks">
            {days.map((day) => (
              <label key={day} className="check day-pick">
                <input type="checkbox" checked={draft.workingDays.includes(day)} onChange={(e) => toggleDay(day, e.target.checked)} />
                <span>{DAY_NAMES[day]}</span>
              </label>
            ))}
          </div>
          <span className="help">A meeting on a holiday is only suggested to move to a working day.</span>
        </div>

        {draft.calendarSync && (
          <>
            <h3>Calendars</h3>
            <div className="row">
              <label className="field">
                <span className="label">Fill in meetings for (days)</span>
                <input type="number" min={1} max={60} value={draft.fillDays} onChange={(e) => set({ fillDays: number(e.target.value, 14) })} />
                <span className="help">Today and the days after it, 1 to 60.</span>
              </label>
              <label className="field">
                <span className="label">Read calendars every (minutes)</span>
                <input type="number" min={5} max={60} value={draft.syncEveryMin} onChange={(e) => set({ syncEveryMin: number(e.target.value, 10) })} />
                <span className="help">5 to 60. Sync now in the account below reads them at once.</span>
              </label>
            </div>
            <CalendarSettings view={props.view} onRefresh={props.onRefresh} />
          </>
        )}

        {draft.calendarSync && draft.holidayCheck && (
          <>
            <h3>Meetings on holidays</h3>
            <p className="help">
              Add your country's holidays to the calendar you sign in with: in Outlook on the web, Calendar → Add
              calendar → Holidays; in Google Calendar, Other calendars → + → Browse calendars of interest → Regional
              holidays. PlanMinder finds such a calendar at the next sync and switches it on.
            </p>
            <label className="field narrow-select">
              <span className="label">Look ahead (days)</span>
              <input type="number" min={14} max={180} value={draft.lookAheadDays} onChange={(e) => set({ lookAheadDays: number(e.target.value, 60) })} />
              <span className="help">How far ahead holidays and meetings are read, 14 to 180 days.</span>
            </label>
          </>
        )}

        {draft.travel && (
          <>
            <h3>Places and travel time</h3>
            <label className="field">
              <span className="label">Home, or where your day starts</span>
              <input
                value={draft.home}
                maxLength={200}
                placeholder="e.g. 12 Elm Road, Springfield"
                onChange={(e) => set({ home: e.target.value })}
              />
              <span className="help">
                Optional. With it, the first place of a day gets a suggestion too, and a place given only by name is
                searched for near here.
              </span>
            </label>
            <label className="field narrow-select">
              <span className="label">How you get around</span>
              <select value={draft.travelMode} onChange={(e) => set({ travelMode: e.target.value as Settings["travelMode"] })}>
                <option value="driving">By car</option>
                <option value="walking">On foot</option>
                <option value="transit">By public transport</option>
              </select>
            </label>
            <label className="check">
              <input type="checkbox" checked={draft.travelLookup} onChange={(e) => set({ travelLookup: e.target.checked })} />
              <span>
                Look travel times up with Apple Maps
                <span className="help">
                  <strong>This sends places to Apple.</strong> For each trip, the two places as written in the blocks or
                  calendar events, and the address above if there is one, go to Apple's maps service. Nothing else from
                  your plan is sent, and an answer is remembered, so the same trip is not asked about again. Switched
                  off, you enter travel times yourself.
                  {!runtime.mapsSupported && " Lookups need the macOS app; here you enter travel times yourself."}
                </span>
              </span>
            </label>
          </>
        )}

        {draft.buzz && (
          <>
            <h3>Buzz status</h3>
            <p className="help">
              When you answer a block or start it, PlanMinder sets your status in Buzz with its emoji and end time, and
              Buzz clears it when the block ends, even if PlanMinder is not running then. Ending a block early clears
              it. Meetings from your calendars always show as “📅 In a meeting”, without their titles.
            </p>
            <label className="check">
              <input type="checkbox" checked={draft.buzzNames} onChange={(e) => set({ buzzNames: e.target.checked })} />
              <span>
                Show the block's name
                <span className="help">Switched off, your status only says “Busy until …”.</span>
              </span>
            </label>
            <div className="permission">
              <p>
                <strong>
                  {!runtime.buzzCli
                    ? "The buzz command was not found."
                    : runtime.buzzShowing
                      ? `Your Buzz status now: ${runtime.buzzShowing}`
                      : "Buzz is ready; your status changes when a block starts."}
                </strong>{" "}
                PlanMinder sets the status with the buzz command that comes with Buzz desktop (buzz.xyz), acting as
                you. It never holds your Buzz key. Pair the command with Buzz desktop once: run this in Terminal and
                approve it in Buzz.
              </p>
              <div className="command">
                <code>{PAIR_BUZZ}</code>
                <button type="button" className="ghost-button" onClick={() => void copy(PAIR_BUZZ)}>
                  {copied === PAIR_BUZZ ? "Copied" : "Copy"}
                </button>
              </div>
              {runtime.buzzProblem && <p className="problem">{runtime.buzzProblem}</p>}
            </div>
          </>
        )}

        {draft.buzzAlerts && (
          <>
            <h3>Buzz alerts</h3>
            <p className="help">
              Buzz never alerts you about messages sent with your own key, so the alert comes from reminderbot, a Buzz
              identity of PlanMinder's own. It sends you a direct message when a block starts ringing (once per block, and again after
              Running late), with the block's name and time, including a meeting's title. Quiet hours and items that
              start quietly send nothing.
            </p>
            <div className="permission">
              {botNpub ? (
                <>
                  <p>
                    <strong>reminderbot's key.</strong> Its secret half is in your keychain (item PlanMinder /
                    buzz-bot-key) and never leaves this Mac; the buzz command signs its messages with it.
                  </p>
                  <div className="command">
                    <code>{botNpub}</code>
                    <button type="button" className="ghost-button" onClick={() => void copy(botNpub)}>
                      {copied === botNpub ? "Copied" : "Copy"}
                    </button>
                  </div>
                  {botHex && (
                    <div className="command">
                      <code>{botHex}</code>
                      <button type="button" className="ghost-button" onClick={() => void copy(botHex)}>
                        {copied === botHex ? "Copied" : "Copy hex"}
                      </button>
                    </div>
                  )}
                </>
              ) : (
                <div className="actions">
                  <button type="button" className="primary-button" onClick={() => void makeBot()}>
                    Make reminderbot
                  </button>
                </div>
              )}
              <ol className="steps">
                <li>Pair the buzz command with Buzz desktop (see Buzz status above, or run {PAIR_BUZZ} once).</li>
                <li>
                  Add reminderbot's key above as a member of your Buzz community. Only the community's owner or an
                  admin can; on a closed relay this is its member list.
                </li>
                <li>Send a test alert. Buzz should then show a message from reminderbot.</li>
              </ol>
              <div className="actions">
                <button type="button" className="ghost-button" disabled={!botNpub || alertBusy} onClick={() => void testAlert()}>
                  {alertBusy ? "Sending…" : "Send a test alert"}
                </button>
              </div>
              {alertNote && <p className={alertNote.ok ? "help" : "problem"}>{alertNote.text}</p>}
              {!alertNote && runtime.buzzAlertProblem && <p className="problem">{runtime.buzzAlertProblem}</p>}
              {!alertNote && !runtime.buzzAlertProblem && runtime.buzzAlertSentAt && (
                <p className="help">Last alert sent at {formatEpoch(runtime.buzzAlertSentAt)}.</p>
              )}
            </div>
          </>
        )}

        <footer className="modal-foot">
          <span />
          <span className="foot-right">
            <button type="button" className="ghost-button" onClick={props.onClose}>
              Cancel
            </button>
            <button type="submit" className="primary-button">
              Save
            </button>
          </span>
        </footer>
      </form>
    </Modal>
  );
}
