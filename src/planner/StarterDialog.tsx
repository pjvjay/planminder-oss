import { useState } from "react";
import type { Activity } from "../types";
import { Modal } from "./Dialogs";

/** Common things people make time for. Picked on the first run; all can be changed later. */
const STARTERS: Omit<Activity, "id" | "muted" | "note" | "location">[] = [
  { name: "Workout", emoji: "🏋️", color: "#e8590c", defaultMinutes: 60, weeklyTarget: 3 },
  { name: "Deep work", emoji: "🎯", color: "#1971c2", defaultMinutes: 90, weeklyTarget: 5 },
  { name: "Reading", emoji: "📚", color: "#7048e8", defaultMinutes: 30, weeklyTarget: 3 },
  { name: "Walk", emoji: "🚶", color: "#2f9e44", defaultMinutes: 30, weeklyTarget: 5 },
  { name: "Meditation", emoji: "🧘", color: "#0c8599", defaultMinutes: 15, weeklyTarget: 5 },
  { name: "Language practice", emoji: "🗣️", color: "#c2255c", defaultMinutes: 30, weeklyTarget: 3 },
  { name: "Practice an instrument", emoji: "🎸", color: "#b08900", defaultMinutes: 30, weeklyTarget: 3 },
  { name: "Family time", emoji: "👪", color: "#e03131", defaultMinutes: 60, weeklyTarget: 2 },
  { name: "Email and admin", emoji: "📧", color: "#5f3dc4", defaultMinutes: 30, weeklyTarget: 5 },
  { name: "Break", emoji: "☕", color: "#868e96", defaultMinutes: 15, weeklyTarget: 0 },
];

/**
 * The first run: which prepared items to start with. Nothing is chosen for
 * the user; closing the dialog starts with none.
 */
export function StarterDialog(props: { onDone: (chosen: Activity[]) => void }) {
  const [picked, setPicked] = useState<Set<string>>(new Set());

  const finish = (names: Set<string>) =>
    props.onDone(
      STARTERS.filter((s) => names.has(s.name)).map((s) => ({
        ...s,
        id: crypto.randomUUID(),
        muted: false,
        note: "",
        location: "",
      })),
    );

  const toggle = (name: string) => {
    const next = new Set(picked);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    setPicked(next);
  };

  return (
    <Modal title="Welcome to PlanMinder" onClose={() => finish(new Set())}>
      <div className="form">
        <p className="help">
          PlanMinder rings like an incoming call when a block of your day starts. Prepared items are the things you
          want to make time for: you drag them onto the timetable. Pick some to start with, or start empty. You can
          rename, change or remove them at any time.
        </p>
        <ul className="starter-list">
          {STARTERS.map((starter) => (
            <li key={starter.name}>
              <label className="check">
                <input type="checkbox" checked={picked.has(starter.name)} onChange={() => toggle(starter.name)} />
                <span>
                  <span className="starter-emoji" aria-hidden="true">
                    {starter.emoji}
                  </span>{" "}
                  {starter.name}
                  <span className="help">
                    {starter.defaultMinutes} min
                    {starter.weeklyTarget > 0 ? `, ${starter.weeklyTarget} times a week` : ""}
                  </span>
                </span>
              </label>
            </li>
          ))}
        </ul>
        <footer className="modal-foot">
          <span />
          <span className="foot-right">
            <button type="button" className="ghost-button" onClick={() => finish(new Set())}>
              Start empty
            </button>
            <button type="button" className="primary-button" disabled={picked.size === 0} onClick={() => finish(picked)}>
              {picked.size === 0 ? "Pick some items" : `Add ${picked.size} ${picked.size === 1 ? "item" : "items"}`}
            </button>
          </span>
        </footer>
      </div>
    </Modal>
  );
}
