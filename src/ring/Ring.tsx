import { useEffect, useState } from "react";
import { api } from "../api";
import { shortPlace } from "../lib/plan";
import { formatEpoch } from "../lib/time";
import type { RingResponse, RingView } from "../types";
import { startRingtone, stopRingtone } from "./sound";

/**
 * A ring takes keyboard focus, so a key or click that was meant for the app
 * underneath could answer it. Nothing is accepted for this long after it appears.
 */
const GUARD_MS = 600;

const HEADING: Record<RingView["kind"], string> = {
  start: "Time for",
  test: "Test ring",
};

function startsText(ring: RingView, now: number): string {
  if (ring.startAt === null || ring.endAt === null) return "";
  const range = `${formatEpoch(ring.startAt)} – ${formatEpoch(ring.endAt)}`;
  const delta = ring.startAt - now;
  if (delta > 50) return `${range} · starts in ${Math.ceil(delta / 60)} min`;
  if (delta > -60) return `${range} · starts now`;
  return `${range} · started ${Math.floor(-delta / 60)} min ago`;
}

export function Ring() {
  const [ring, setRing] = useState<RingView | null>(null);
  const [armed, setArmed] = useState(false);
  const [lateMenu, setLateMenu] = useState(false);
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  const [shownAt, setShownAt] = useState(now);

  useEffect(() => {
    void api.getRing().then(setRing);
    const stop = api.onRingChanged(setRing);
    const timer = window.setInterval(() => setNow(Math.floor(Date.now() / 1000)), 500);
    return () => {
      stop();
      window.clearInterval(timer);
    };
  }, []);

  const ringId = ring?.id;
  const kind = ring?.kind;
  const sound = ring?.sound;
  useEffect(() => {
    if (ringId === undefined) return;
    setArmed(false);
    setLateMenu(false);
    setShownAt(Math.floor(Date.now() / 1000));
    const guard = window.setTimeout(() => setArmed(true), GUARD_MS);
    if (sound) {
      startRingtone(
        "ring",
        () => void api.beep(),
        (state) => void api.ringReady(state),
      );
    } else {
      void api.ringReady("off");
    }
    return () => {
      window.clearTimeout(guard);
      stopRingtone();
    };
  }, [ringId, kind, sound]);

  const respond = (response: RingResponse) => {
    if (!ring || !armed) return;
    stopRingtone();
    void api.ringResponse(ring.id, response);
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Enter" || !ring || !armed) return;
      event.preventDefault();
      stopRingtone();
      const response: RingResponse = ring.kind === "start" ? { kind: "answer" } : { kind: "dismiss" };
      void api.ringResponse(ring.id, response);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ring, armed]);

  if (!ring) return <div className="ring ring-empty" />;

  // A block with travel time rings early: it is time to leave, not to begin.
  const leaving = ring.kind === "start" && ring.travelMin !== null && ring.travelMin > 0;
  // The bar at the bottom runs out when the ring closes by itself.
  const total = Math.max(ring.until - shownAt, 1);
  const left = Math.max(ring.until - now, 0);

  return (
    <div className={`ring ring-${ring.kind}${armed ? "" : " guarded"}`} style={{ ["--c" as string]: ring.color || "#1971c2" }}>
      <div className="ring-drag" data-tauri-drag-region />
      <div className="ring-avatar" aria-hidden="true">
        <span>{ring.emoji || "🔔"}</span>
      </div>
      <p className="ring-heading">{leaving ? "Time to leave for" : HEADING[ring.kind]}</p>
      <h1 className="ring-title">{ring.title}</h1>
      <p className="ring-detail">
        {leaving && `About ${ring.travelMin} min${ring.place ? ` to ${shortPlace(ring.place, 34)}` : " to get there"} · `}
        {startsText(ring, now)}
      </p>
      {ring.note && <p className="ring-note">{ring.note}</p>}

      {ring.kind === "start" && !lateMenu && (
        <div className="ring-buttons">
          <button className="ring-button decline" onClick={() => respond({ kind: "decline" })}>
            Decline
          </button>
          <button className="ring-button neutral" onClick={() => armed && setLateMenu(true)}>
            Running late
          </button>
          <button className="ring-button answer" onClick={() => respond({ kind: "answer" })}>
            {leaving ? "Leaving now" : "Answer"}
          </button>
        </div>
      )}
      {ring.kind === "start" && !lateMenu && ring.joinHost && ring.blockId && (
        <div className="ring-links">
          <button
            className="ring-link"
            onClick={() => {
              if (!armed || !ring.blockId) return;
              // Only on this click is the meeting link opened.
              void api.openJoin(ring.blockId);
              respond({ kind: "answer" });
            }}
          >
            Answer and open the meeting ({ring.joinHost})
          </button>
        </div>
      )}
      {ring.kind === "start" && lateMenu && (
        <div className="ring-buttons">
          <span className="ring-ask">Ring again in</span>
          {[5, 10, 15].map((minutes) => (
            <button key={minutes} className="ring-button neutral" onClick={() => respond({ kind: "late", minutes })}>
              {minutes} min
            </button>
          ))}
          <button className="ring-button plain" onClick={() => setLateMenu(false)}>
            Back
          </button>
        </div>
      )}
      {ring.kind === "test" && (
        <div className="ring-buttons">
          <button className="ring-button answer" onClick={() => respond({ kind: "dismiss" })}>
            Close
          </button>
        </div>
      )}

      <div className="ring-timer" aria-hidden="true">
        <span style={{ width: `${Math.min(100, (left / total) * 100)}%` }} />
      </div>
    </div>
  );
}
