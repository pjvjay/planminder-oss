import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { locationOf, realPlace, resolveBlock } from "../lib/plan";
import { formatDay, formatMinutes, formatRange, parseTimeInput, toTimeInput } from "../lib/time";
import { TRAVEL_ICON, estimateText, tripFor } from "../lib/travel";
import type { Activity, Block, BlockAction, CalendarSource, Leg, TravelMode } from "../types";

const COLORS = ["#1971c2", "#0c8599", "#2f9e44", "#e8590c", "#e03131", "#c2255c", "#7048e8", "#5f3dc4", "#b08900", "#868e96"];
const EMOJI = ["🎯", "🏋️", "🎨", "📚", "✍️", "💻", "📧", "🧘", "🍽️", "☕", "🛒", "🎸", "🚶", "😴", "👪", "📌"];
export function Modal(props: { title: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const { onClose } = props;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div className="backdrop" onPointerDown={(event) => event.target === event.currentTarget && props.onClose()}>
      <div
        className={`modal${props.wide ? " wide" : ""}`}
        role="dialog"
        aria-modal="true"
        aria-label={props.title}
      >
        <header className="modal-head">
          <h2>{props.title}</h2>
          <button className="icon-button" aria-label="Close" onClick={props.onClose}>
            ×
          </button>
        </header>
        {props.children}
      </div>
    </div>
  );
}

function PlaceField(props: { value: string; placeholder?: string; help: string; onChange: (value: string) => void }) {
  return (
    <label className="field">
      <span className="label">Place</span>
      <input
        value={props.value}
        maxLength={200}
        placeholder={props.placeholder ?? "Address or place name, e.g. City Gym, 5 Main St"}
        onChange={(event) => props.onChange(event.target.value)}
      />
      <span className="help">{props.help}</span>
    </label>
  );
}

/** The longest travel time a block can have; the same limit as on the Rust side. */
const MAX_TRAVEL_MINUTES = 360;

/**
 * The travel decision for one block: leave this many minutes early, or no
 * travel needed. It takes effect at once, without the dialog's Save.
 */
function TravelFields(props: {
  block: Block;
  leg: Leg | null;
  mode: TravelMode;
  ringLeadMin: number;
  onTravel: (minutes: number | null) => void;
}) {
  const { block, leg } = props;
  const decided = block.travelMin;
  const [minutes, setMinutes] = useState(String((decided && decided > 0 ? decided : leg?.estimateMin) ?? ""));
  const typed = Math.round(Number(minutes));
  const valid = minutes.trim() !== "" && Number.isFinite(typed) && typed >= 1 && typed <= MAX_TRAVEL_MINUTES;
  const trip = leg ? tripFor(leg, block.startMin) : null;

  let status = "Nothing is set yet, so it rings when it starts.";
  if (decided === 0) status = "Set: no travel time. It rings when it starts.";
  else if (decided !== null) {
    const ringAt = formatMinutes(Math.max(block.startMin - decided - props.ringLeadMin, 0));
    status = `Set: ${decided} min. It rings at ${ringAt} as “Time to leave”.`;
  }

  return (
    <div className="travel-box">
      <span className="label">{TRAVEL_ICON[props.mode]} Getting there</span>
      <p className="help">
        {leg
          ? estimateText(leg, props.mode)
          : "PlanMinder sees no trip before this block: it is at the same place as the block before, or it is the day's first place and Settings has no home address. You can still set a travel time."}
        {trip && trip.shortBy > 0 && (
          <strong>
            {" "}
            That is {trip.shortBy} min more than the free time before this block.
          </strong>
        )}
      </p>
      <div className="travel-row">
        <label>
          Leave
          <input
            type="number"
            min={1}
            max={MAX_TRAVEL_MINUTES}
            value={minutes}
            aria-label="Minutes of travel"
            onChange={(event) => setMinutes(event.target.value)}
          />
          min early
        </label>
        <button type="button" className="ghost-button" disabled={!valid || typed === decided} onClick={() => props.onTravel(typed)}>
          {decided !== null && decided > 0 ? "Change" : "Set"}
        </button>
        <button type="button" className="ghost-button" disabled={decided === 0} onClick={() => props.onTravel(0)}>
          No travel needed
        </button>
        {decided !== null && (
          <button type="button" className="link-button" onClick={() => props.onTravel(null)}>
            Clear
          </button>
        )}
      </div>
      <p className="help">{status}</p>
    </div>
  );
}

function MuteField(props: { muted: boolean; onChange: (muted: boolean) => void }) {
  return (
    <label className="check">
      <input type="checkbox" checked={props.muted} onChange={(event) => props.onChange(event.target.checked)} />
      <span>
        Start quietly, without a ring
        <span className="help">It begins by itself at its time and posts a notification.</span>
      </span>
    </label>
  );
}

/** A delete button that asks once more before it acts. */
function ConfirmDelete(props: { label: string; onConfirm: () => void }) {
  const [asking, setAsking] = useState(false);
  if (!asking) {
    return (
      <button type="button" className="danger-button" onClick={() => setAsking(true)}>
        {props.label}
      </button>
    );
  }
  return (
    <span className="confirm">
      <button type="button" className="danger-button solid" onClick={props.onConfirm}>
        Yes, delete
      </button>
      <button type="button" className="ghost-button" onClick={() => setAsking(false)}>
        Keep
      </button>
    </span>
  );
}

export function ActivityDialog(props: {
  activity: Activity | null;
  /** The travel feature is on, so items have a place. */
  travelOn: boolean;
  onClose: () => void;
  onSave: (activity: Activity) => void;
  onDelete: (id: string) => void;
}) {
  const existing = props.activity;
  const [name, setName] = useState(existing?.name ?? "");
  const [emoji, setEmoji] = useState(existing?.emoji ?? "🎯");
  const [color, setColor] = useState(existing?.color ?? COLORS[0]);
  const [minutes, setMinutes] = useState(existing?.defaultMinutes ?? 60);
  const [target, setTarget] = useState(existing?.weeklyTarget ?? 1);
  const [note, setNote] = useState(existing?.note ?? "");
  const [muted, setMuted] = useState(existing?.muted ?? false);
  const [location, setLocation] = useState(existing?.location ?? "");

  const save = () => {
    props.onSave({
      id: existing?.id ?? crypto.randomUUID(),
      name: name.trim(),
      emoji: emoji.trim() || "📌",
      color,
      defaultMinutes: Math.min(Math.max(Math.round(minutes) || 60, 5), 720),
      weeklyTarget: Math.min(Math.max(Math.round(target) || 0, 0), 21),
      muted,
      note: note.trim(),
      location: location.trim(),
    });
  };

  return (
    <Modal title={existing ? "Change item" : "New item"} onClose={props.onClose}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          if (name.trim()) save();
        }}
      >
        <div className="row">
          <label className="field grow">
            <span className="label">Name</span>
            <input autoFocus value={name} placeholder="e.g. Workout" onChange={(event) => setName(event.target.value)} />
          </label>
          <label className="field narrow">
            <span className="label">Symbol</span>
            <input value={emoji} maxLength={8} onChange={(event) => setEmoji(event.target.value)} />
          </label>
        </div>
        <div className="swatches" aria-label="Symbol suggestions">
          {EMOJI.map((symbol) => (
            <button key={symbol} type="button" className={symbol === emoji ? "on" : ""} onClick={() => setEmoji(symbol)}>
              {symbol}
            </button>
          ))}
        </div>
        <div className="swatches colors" aria-label="Colour">
          {COLORS.map((value) => (
            <button
              key={value}
              type="button"
              aria-label={`Colour ${value}`}
              className={value === color ? "on" : ""}
              style={{ background: value }}
              onClick={() => setColor(value)}
            />
          ))}
        </div>
        <div className="row">
          <label className="field">
            <span className="label">Usual length (minutes)</span>
            <input type="number" min={5} max={720} step={5} value={minutes} onChange={(event) => setMinutes(Number(event.target.value))} />
          </label>
          <label className="field">
            <span className="label">Times a week</span>
            <input type="number" min={0} max={21} value={target} onChange={(event) => setTarget(Number(event.target.value))} />
            <span className="help">0 for no weekly target.</span>
          </label>
        </div>
        {props.travelOn && (
          <PlaceField
            value={location}
            help="Optional. With a place, PlanMinder suggests travel time when the block before it is somewhere else."
            onChange={setLocation}
          />
        )}
        <label className="field">
          <span className="label">Note shown when it rings</span>
          <input value={note} placeholder="e.g. Bring the gym bag" onChange={(event) => setNote(event.target.value)} />
        </label>
        <MuteField muted={muted} onChange={setMuted} />
        <footer className="modal-foot">
          {existing ? <ConfirmDelete label="Delete item" onConfirm={() => props.onDelete(existing.id)} /> : <span />}
          <span className="foot-right">
            <button type="button" className="ghost-button" onClick={props.onClose}>
              Cancel
            </button>
            <button type="submit" className="primary-button" disabled={!name.trim()}>
              {existing ? "Save" : "Add item"}
            </button>
          </span>
        </footer>
      </form>
    </Modal>
  );
}

/** "teams.microsoft.com" for an https link, or null. */
function linkHost(link: string | null): string | null {
  if (!link) return null;
  try {
    const url = new URL(link);
    return url.protocol === "https:" ? url.host : null;
  } catch {
    return null;
  }
}

export function BlockDialog(props: {
  block: Block;
  activities: Activity[];
  isToday: boolean;
  /** For a block from a calendar: that calendar, if it is still listed. */
  calendar: CalendarSource | null;
  /** The block was drawn or dropped just now and is not in the plan until it is added here. */
  draft?: boolean;
  /** The trip to this block from the place before it, if there is one. */
  leg: Leg | null;
  /** The travel feature is on: places and travel time are shown. */
  travelOn: boolean;
  travelMode: TravelMode;
  ringLeadMin: number;
  onTravel: (minutes: number | null) => void;
  onJoin: () => void;
  onClose: () => void;
  onSave: (block: Block) => void;
  onDelete: () => void;
  onAction: (action: BlockAction) => void;
  onEditItem: (activity: Activity) => void;
}) {
  const { block } = props;
  const draft = props.draft === true;
  // A new block can still become one of the prepared items.
  const [activityId, setActivityId] = useState(block.activityId);
  const look = resolveBlock(draft ? { ...block, activityId } : block, props.activities);
  const [start, setStart] = useState(toTimeInput(block.startMin));
  const [end, setEnd] = useState(block.endMin >= 1440 ? "24:00" : toTimeInput(block.endMin));
  const [title, setTitle] = useState(block.title);
  const [emoji, setEmoji] = useState(block.emoji);
  const [note, setNote] = useState(block.note);
  const [muted, setMuted] = useState(block.muted);
  const [location, setLocation] = useState(block.location);
  const [problem, setProblem] = useState<string | null>(null);

  const save = () => {
    const startMin = parseTimeInput(start);
    // A time field cannot hold 24:00, so 00:00 as the end means midnight.
    const typedEnd = parseTimeInput(end);
    const endMin = typedEnd === 0 ? 1440 : typedEnd;
    if (startMin === null || endMin === null) return setProblem("Enter both times.");
    if (endMin - startMin < 5) return setProblem("The block must end at least 5 minutes after it starts.");
    if (!look.activity && !title.trim()) return setProblem("Give the block a name.");
    props.onSave({
      ...block,
      startMin,
      endMin,
      location: location.trim(),
      ...(look.activity
        ? draft
          ? { activityId: look.activity.id, title: "", emoji: "", color: "" }
          : {}
        : {
            title: title.trim(),
            emoji: emoji.trim() || "📌",
            note: note.trim(),
            muted,
          }),
    });
  };

  const actions: { action: BlockAction; label: string }[] = [];
  if (!draft) {
    if (props.isToday && (block.status === "planned" || block.status === "missed" || block.status === "skipped")) {
      actions.push({ action: "start", label: "Start now" });
    }
    if (block.status === "active") actions.push({ action: "done", label: "Mark done" });
    if (block.status === "planned" || block.status === "active") actions.push({ action: "skip", label: "Skip" });
    if (block.status !== "planned") actions.push({ action: "reset", label: "Back to planned" });
  }

  // Travel time can be set for a block that is in the plan and is somewhere.
  const savedPlace = realPlace(locationOf(block, props.activities));
  const travel = props.travelOn && !draft && (props.leg !== null || savedPlace !== null || (block.travelMin ?? 0) > 0) && (
    <TravelFields
      // Starts afresh when the decision or the estimate changes under it.
      key={`${block.travelMin}:${props.leg?.estimateMin}`}
      block={block}
      leg={props.leg}
      mode={props.travelMode}
      ringLeadMin={props.ringLeadMin}
      onTravel={props.onTravel}
    />
  );

  // A block from a calendar follows the calendar: only its travel time is set here.
  if (block.sourceCalendar) {
    const host = linkHost(block.joinUrl);
    return (
      <Modal title={`${look.emoji} ${look.title}`} onClose={props.onClose}>
        <div className="form">
          <p className="summary">
            {formatDay(block.date)} · {formatRange(block.startMin, block.endMin)}
            {props.travelOn && block.location && ` · 📍 ${block.location}`}
          </p>
          <p className="help">
            From {props.calendar ? `the calendar “${props.calendar.name}”` : "a calendar"}. Its name, time and place
            are changed in the calendar and follow here at the next sync.{" "}
            {block.muted ? "It starts quietly, without a ring." : "It rings when it starts."}
          </p>
          {actions.length > 0 && (
            <div className="actions">
              {actions.map(({ action, label }) => (
                <button key={action} type="button" className="ghost-button" onClick={() => props.onAction(action)}>
                  {label}
                </button>
              ))}
            </div>
          )}
          {travel}
          <footer className="modal-foot">
            {host ? (
              <button type="button" className="ghost-button" onClick={props.onJoin}>
                Open the meeting link ({host})
              </button>
            ) : (
              <span />
            )}
            <span className="foot-right">
              <button type="button" className="primary-button" onClick={props.onClose}>
                Close
              </button>
            </span>
          </footer>
        </div>
      </Modal>
    );
  }

  return (
    <Modal title={draft ? "New block" : `${look.emoji} ${look.title}`} onClose={props.onClose}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <p className="summary">
          {formatDay(block.date)} · {formatRange(block.startMin, block.endMin)}
        </p>
        {actions.length > 0 && (
          <div className="actions">
            {actions.map(({ action, label }) => (
              <button key={action} type="button" className="ghost-button" onClick={() => props.onAction(action)}>
                {label}
              </button>
            ))}
          </div>
        )}
        {draft && props.activities.length > 0 && (
          <label className="field">
            <span className="label">What it is</span>
            <select value={activityId ?? ""} onChange={(event) => setActivityId(event.target.value || null)}>
              <option value="">Something new, named below</option>
              {props.activities.map((activity) => (
                <option key={activity.id} value={activity.id}>
                  {activity.emoji} {activity.name}
                </option>
              ))}
            </select>
          </label>
        )}
        <div className="row">
          <label className="field">
            <span className="label">Starts</span>
            <input type="time" step={300} value={start} onChange={(event) => setStart(event.target.value)} />
          </label>
          <label className="field">
            <span className="label">Ends</span>
            <input type="time" step={300} value={end === "24:00" ? "00:00" : end} onChange={(event) => setEnd(event.target.value)} />
          </label>
        </div>
        {look.activity ? (
          <>
            {!draft && (
              <p className="help">
                This block follows the prepared item “{look.activity.name}”.{" "}
                <button type="button" className="link-button" onClick={() => props.onEditItem(look.activity as Activity)}>
                  Change the item
                </button>
              </p>
            )}
            {props.travelOn && (
              <PlaceField
                value={location}
                placeholder={look.activity.location ? `As the item: ${look.activity.location}` : undefined}
                help={
                  look.activity.location
                    ? "Only for this block. Empty means the item's place."
                    : "Only for this block. Used to suggest travel time."
                }
                onChange={setLocation}
              />
            )}
          </>
        ) : (
          <>
            <div className="row">
              <label className="field grow">
                <span className="label">Name</span>
                <input
                  autoFocus
                  value={title}
                  placeholder={draft ? "e.g. Dentist" : undefined}
                  onChange={(event) => setTitle(event.target.value)}
                  onFocus={(event) => event.target.select()}
                />
              </label>
              <label className="field narrow">
                <span className="label">Symbol</span>
                <input value={emoji} maxLength={8} onChange={(event) => setEmoji(event.target.value)} />
              </label>
            </div>
            {props.travelOn && (
              <PlaceField
                value={location}
                help="Optional. With a place, PlanMinder suggests travel time when the block before it is somewhere else."
                onChange={setLocation}
              />
            )}
            <label className="field">
              <span className="label">Note shown when it rings</span>
              <input value={note} onChange={(event) => setNote(event.target.value)} />
            </label>
            <MuteField muted={muted} onChange={setMuted} />
          </>
        )}
        {travel}
        {problem && <p className="problem">{problem}</p>}
        <footer className="modal-foot">
          {draft ? <span /> : <ConfirmDelete label="Remove from this day" onConfirm={props.onDelete} />}
          <span className="foot-right">
            <button type="button" className="ghost-button" onClick={props.onClose}>
              Cancel
            </button>
            <button type="submit" className="primary-button" disabled={draft && !look.activity && !title.trim()}>
              {draft ? "Add to the day" : "Save"}
            </button>
          </span>
        </footer>
      </form>
    </Modal>
  );
}
