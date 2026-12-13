import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import { api, errorText, inApp } from "../api";
import { blankBlock, drawSlot, placeBlock, resizeEnd, resolveBlock, type Slot } from "../lib/plan";
import { holidaysOn, meetingsOnHolidays } from "../lib/holidays";
import { addDays, followToday, formatDay, formatEpoch, formatMinutes, minutesNow, toDateKey, weekDays } from "../lib/time";
import type { Activity, AppView, Block } from "../types";
import { ActivityDialog, BlockDialog } from "./Dialogs";
import { SettingsDialog } from "./SettingsDialog";
import { SidePane } from "./SidePane";
import { StarterDialog } from "./StarterDialog";
import { PX_PER_MIN, Timetable } from "./Timetable";

/** What is being dragged. */
export type Drag =
  | { kind: "new"; activity: Activity | null; length: number; emoji: string; title: string; color: string }
  | { kind: "move"; block: Block; grabMin: number }
  | { kind: "resize"; block: Block }
  /** Pressed on empty time at `anchorMin` and dragging out a new block. */
  | { kind: "draw"; anchorMin: number };

export interface DragState {
  drag: Drag;
  x: number;
  y: number;
  /** Where it would land, or null if it cannot be dropped here. */
  slot: Slot | null;
}

type Dialog =
  | { kind: "activity"; activity: Activity | null }
  | { kind: "block"; blockId: string }
  /** A block that was drawn or dropped and is not saved until it has a name. */
  | { kind: "draft"; block: Block }
  | { kind: "settings" }
  | null;

export function App() {
  const [view, setView] = useState<AppView | null>(null);
  const [date, setDate] = useState(() => toDateKey(new Date()));
  const [dialog, setDialog] = useState<Dialog>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [dragState, setDragState] = useState<DragState | null>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);

  const refresh = useCallback(async () => {
    try {
      setView(await api.getState());
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const stop = api.onStateChanged(() => void refresh());
    const timer = window.setInterval(() => void refresh(), 20_000);
    return () => {
      stop();
      window.clearInterval(timer);
    };
  }, [refresh]);

  // The app stays open in the menu bar for days: after midnight a planner that
  // showed today moves on to the new today.
  const seenToday = useRef<string | null>(null);
  const runtimeToday = view?.runtime.today ?? null;
  useEffect(() => {
    if (runtimeToday === null) return;
    const previous = seenToday.current;
    seenToday.current = runtimeToday;
    setDate((shown) => followToday(shown, previous, runtimeToday));
  }, [runtimeToday]);

  useEffect(() => {
    if (!error) return;
    const timer = window.setTimeout(() => setError(null), 6000);
    return () => window.clearTimeout(timer);
  }, [error]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 5000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const dayBlocks = useMemo(
    () => (view ? view.blocks.filter((b) => b.date === date).sort((a, b) => a.startMin - b.startMin) : []),
    [view, date],
  );

  // The pointer handlers below outlive a render, so they read the latest values from here.
  const latest = useRef({ dayBlocks, date });
  latest.current = { dayBlocks, date };

  /** Runs a change, shows its error if it is refused, and says whether it was made. */
  const run = useCallback(
    async (action: () => Promise<unknown>): Promise<boolean> => {
      let made = true;
      try {
        await action();
      } catch (e) {
        setError(errorText(e));
        made = false;
      }
      await refresh();
      return made;
    },
    [refresh],
  );

  /** A dialog closes once its change is made; if the change is refused it stays open with what was typed. */
  const runAndClose = (action: () => Promise<unknown>) =>
    run(action).then((made) => {
      if (made) setDialog(null);
      return made;
    });

  const slotAt = (drag: Drag, x: number, y: number): Slot | null => {
    const grid = gridRef.current;
    const scroller = scrollRef.current;
    if (!grid || !scroller) return null;
    const area = scroller.getBoundingClientRect();
    const inside = x >= area.left && x <= area.right && y >= area.top && y <= area.bottom;
    const minute = (y - grid.getBoundingClientRect().top) / PX_PER_MIN;
    // A drawn block follows the pointer up or down, also past the edge of the view.
    if (drag.kind === "draw") return drawSlot(latest.current.dayBlocks, drag.anchorMin, minute);
    const others = latest.current.dayBlocks.filter((b) => drag.kind === "new" || b.id !== drag.block.id);
    if (drag.kind === "resize") {
      return { startMin: drag.block.startMin, endMin: resizeEnd(others, drag.block, minute) };
    }
    if (!inside) return null;
    if (drag.kind === "new") return placeBlock(others, minute - 8, drag.length, true);
    return placeBlock(others, minute - drag.grabMin, drag.block.endMin - drag.block.startMin, false);
  };

  const drop = async (drag: Drag, slot: Slot) => {
    if (drag.kind === "draw" || (drag.kind === "new" && !drag.activity)) {
      // Not in the plan yet: the dialog asks what it is, and Cancel leaves no trace.
      setDialog({ kind: "draft", block: blankBlock(latest.current.date, slot, null) });
    } else if (drag.kind === "new") {
      await run(() => api.saveBlock(blankBlock(latest.current.date, slot, drag.activity)));
    } else if (slot.startMin !== drag.block.startMin || slot.endMin !== drag.block.endMin) {
      await run(() => api.saveBlock({ ...drag.block, startMin: slot.startMin, endMin: slot.endMin }));
    }
  };

  /**
   * Starts a drag on pointer down. Dragging uses pointer events, not the
   * browser's drag and drop, which a desktop web view does not always deliver.
   * A press that never moves counts as a click.
   */
  const startDrag = (event: ReactPointerEvent, drag: Drag, onClick?: () => void) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const origin = { x: event.clientX, y: event.clientY };
    let active = false;
    let last: DragState | null = null;

    const move = (e: PointerEvent) => {
      if (!active && Math.hypot(e.clientX - origin.x, e.clientY - origin.y) < 5) return;
      active = true;
      const scroller = scrollRef.current;
      if (scroller) {
        const area = scroller.getBoundingClientRect();
        if (e.clientX >= area.left && e.clientX <= area.right) {
          if (e.clientY < area.top + 40) scroller.scrollTop -= 16;
          else if (e.clientY > area.bottom - 40) scroller.scrollTop += 16;
        }
      }
      last = { drag, x: e.clientX, y: e.clientY, slot: slotAt(drag, e.clientX, e.clientY) };
      setDragState(last);
    };
    const finish = (commit: boolean) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      document.body.classList.remove("dragging", "sizing");
      setDragState(null);
      if (!commit) return;
      if (!active) onClick?.();
      else if (last?.slot) void drop(drag, last.slot);
    };
    const up = () => finish(true);
    const cancel = () => finish(false);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    document.body.classList.add("dragging");
    if (drag.kind === "draw" || drag.kind === "resize") document.body.classList.add("sizing");
  };

  /** Adds a drawn or dropped block once the dialog has given it a name. It stays open if that fails. */
  const addDraft = async (block: Block) => {
    try {
      await api.saveBlock(block);
      setDialog(null);
    } catch (e) {
      setError(errorText(e));
    }
    await refresh();
  };

  const setTravel = (blockId: string, minutes: number | null) => void run(() => api.setTravel(blockId, minutes));

  if (!view) {
    return <div className="loading">{error ?? "Opening your plan…"}</div>;
  }

  const { runtime, settings } = view;
  const today = runtime.today;
  const week = weekDays(date, settings.weekStartsOn);
  const current = view.blocks.find((b) => b.id === runtime.currentBlockId) ?? null;
  const currentLook = current ? resolveBlock(current, view.activities) : null;
  const paused = runtime.pausedUntil !== null && runtime.pausedUntil > runtime.now;
  const dialogBlock = dialog?.kind === "block" ? view.blocks.find((b) => b.id === dialog.blockId) : undefined;
  const dayLegs = view.legs.filter((leg) => leg.date === date);
  // Travel is suggested for what is still ahead, not for days gone by.
  const suggestTravel = date >= today;
  const onHoliday = meetingsOnHolidays(
    { ...view, kept: settings.keptOnHolidays, workingDays: settings.workingDays },
    { today, minute: minutesNow() },
  );
  const dayHolidays = holidaysOn(date, view.holidays);
  const holiday =
    dayHolidays.length > 0
      ? {
          names: dayHolidays.map((h) => h.name),
          // With their times: past the days the timetable is filled for, they are not on it as blocks.
          meetings: onHoliday
            .filter((c) => c.meeting.date === date)
            .map((c) => `${c.meeting.title} at ${formatMinutes(c.meeting.startMin)}`),
        }
      : null;

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" aria-hidden="true" />
          PlanMinder
        </div>
        <div className="daynav">
          <button className="icon-button" aria-label="Previous day" onClick={() => setDate(addDays(date, -1))}>
            ‹
          </button>
          <button className="ghost-button" onClick={() => setDate(today)} disabled={date === today}>
            Today
          </button>
          <button className="icon-button" aria-label="Next day" onClick={() => setDate(addDays(date, 1))}>
            ›
          </button>
          <h1>{formatDay(date)}</h1>
        </div>
        <div className="topbar-right">
          {!inApp && <span className="chip chip-off">Browser preview: nothing rings</span>}
          {runtime.quietNow && <span className="chip chip-off">Quiet hours</span>}
          {paused ? (
            <span className="chip chip-warn">
              <span className="chip-dot" aria-hidden="true" />
              Paused until {formatEpoch(runtime.pausedUntil ?? 0)}
              <button className="chip-action" onClick={() => void run(() => api.pauseAll(0))}>
                Resume
              </button>
            </span>
          ) : (
            <select
              className="pause-select"
              aria-label="Pause rings"
              value=""
              onChange={(event) => {
                const minutes = Number(event.target.value);
                if (minutes > 0) void run(() => api.pauseAll(minutes));
              }}
            >
              <option value="">Pause…</option>
              <option value="30">Pause rings for 30 minutes</option>
              <option value="60">For 1 hour</option>
              <option value="120">For 2 hours</option>
              <option value="480">For 8 hours</option>
            </select>
          )}
          <button className="ghost-button" onClick={() => setDialog({ kind: "settings" })}>
            Settings
          </button>
        </div>
      </header>

      <nav className="weekstrip" aria-label="Days of this week">
        {week.map((key) => {
          const blocks = view.blocks.filter((b) => b.date === key && b.status !== "skipped");
          const minutes = blocks.reduce((sum, b) => sum + (b.endMin - b.startMin), 0);
          const holidayName = holidaysOn(key, view.holidays)[0]?.name;
          const load = blocks.length === 0 ? "Nothing planned" : `${blocks.length} · ${Math.round(minutes / 6) / 10} h`;
          return (
            <button
              key={key}
              className={`weekday${key === date ? " selected" : ""}${key === today ? " today" : ""}${holidayName ? " holiday" : ""}`}
              title={holidayName ? `${holidayName} (public holiday)` : undefined}
              onClick={() => setDate(key)}
            >
              <span className="weekday-name">{formatDay(key, "short")}</span>
              <span className="weekday-load">{holidayName ? `🎉 ${holidayName}${blocks.length > 0 ? ` · ${load}` : ""}` : load}</span>
            </button>
          );
        })}
        <div className="now-card">
          {current && currentLook ? (
            <>
              <span className="now-label">Now</span>
              <span className="now-title">
                {currentLook.emoji} {currentLook.title}
              </span>
              <span className="now-meta">until {formatMinutes(current.endMin)}</span>
            </>
          ) : (
            <>
              <span className="now-label">Now</span>
              <span className="now-meta">Nothing planned</span>
            </>
          )}
        </div>
      </nav>

      <main className="workspace">
        <Timetable
          date={date}
          isToday={date === today}
          blocks={dayBlocks}
          activities={view.activities}
          currentBlockId={runtime.currentBlockId}
          travelOn={settings.travel}
          legs={dayLegs}
          holiday={holiday}
          suggestTravel={suggestTravel}
          travelMode={settings.travelMode}
          draft={dialog?.kind === "draft" && dialog.block.date === date ? dialog.block : null}
          dragState={dragState}
          gridRef={gridRef}
          scrollRef={scrollRef}
          onBlockPointerDown={(event, block, minuteInBlock) =>
            startDrag(event, { kind: "move", block, grabMin: minuteInBlock }, () =>
              setDialog({ kind: "block", blockId: block.id }),
            )
          }
          onBlockClick={(block) => setDialog({ kind: "block", blockId: block.id })}
          onResizePointerDown={(event, block) => startDrag(event, { kind: "resize", block })}
          onLanePointerDown={(event, minute) => startDrag(event, { kind: "draw", anchorMin: minute })}
          onTravel={setTravel}
        />
        <SidePane
          view={view}
          week={week}
          legs={suggestTravel ? dayLegs : []}
          onTravel={setTravel}
          onOpenBlock={(blockId) => setDialog({ kind: "block", blockId })}
          onItemPointerDown={(event, activity) =>
            startDrag(
              event,
              activity
                ? {
                    kind: "new",
                    activity,
                    length: activity.defaultMinutes,
                    emoji: activity.emoji,
                    title: activity.name,
                    color: activity.color,
                  }
                : { kind: "new", activity: null, length: 60, emoji: "📌", title: "One-off block", color: "#868e96" },
              activity ? () => setDialog({ kind: "activity", activity }) : undefined,
            )
          }
          onNewItem={() => setDialog({ kind: "activity", activity: null })}
          onHoliday={onHoliday}
          onShowDay={setDate}
          onOpenEvent={(calendar, eventId) => void run(() => api.openEvent(calendar, eventId))}
          onKeep={(calendar, eventId) => void run(() => api.keepOnHoliday(calendar, eventId))}
        />
      </main>

      {dragState && (dragState.drag.kind === "new" || dragState.drag.kind === "move") && (
        <div
          className={`drag-ghost${dragState.slot ? " can-drop" : ""}`}
          style={{ left: dragState.x + 14, top: dragState.y + 14 }}
        >
          {dragState.drag.kind === "new"
            ? `${dragState.drag.emoji} ${dragState.drag.title}`
            : resolveBlock(dragState.drag.block, view.activities).title}
          {dragState.slot && <span> · {formatMinutes(dragState.slot.startMin)}</span>}
        </div>
      )}

      {dialog?.kind === "activity" && (
        <ActivityDialog
          activity={dialog.activity}
          travelOn={settings.travel}
          onClose={() => setDialog(null)}
          onSave={(activity) => void runAndClose(() => api.saveActivity(activity))}
          onDelete={(id) => void runAndClose(() => api.deleteActivity(id))}
        />
      )}
      {dialog?.kind === "block" && dialogBlock && (
        <BlockDialog
          block={dialogBlock}
          activities={view.activities}
          isToday={dialogBlock.date === today}
          calendar={view.calendars.find((c) => c.key === dialogBlock.sourceCalendar) ?? null}
          leg={view.legs.find((leg) => leg.blockId === dialogBlock.id) ?? null}
          travelOn={settings.travel}
          travelMode={settings.travelMode}
          ringLeadMin={settings.ringLeadMin}
          onTravel={(minutes) => setTravel(dialogBlock.id, minutes)}
          onClose={() => setDialog(null)}
          onSave={(block) => void runAndClose(() => api.saveBlock(block))}
          onDelete={() => void runAndClose(() => api.deleteBlock(dialogBlock.id))}
          onJoin={() => void run(() => api.openJoin(dialogBlock.id))}
          onAction={(action) => void runAndClose(() => api.blockAction(dialogBlock.id, action))}
          onEditItem={(activity) => setDialog({ kind: "activity", activity })}
        />
      )}
      {dialog?.kind === "draft" && (
        <BlockDialog
          draft
          block={dialog.block}
          activities={view.activities}
          isToday={dialog.block.date === today}
          calendar={null}
          leg={null}
          travelOn={settings.travel}
          travelMode={settings.travelMode}
          ringLeadMin={settings.ringLeadMin}
          onTravel={() => {}}
          onClose={() => setDialog(null)}
          onSave={(block) => void addDraft(block)}
          onDelete={() => setDialog(null)}
          onJoin={() => {}}
          onAction={() => {}}
          onEditItem={() => {}}
        />
      )}
      {dialog?.kind === "settings" && (
        <SettingsDialog
          view={view}
          onClose={() => setDialog(null)}
          onSave={(next) => run(() => api.saveSettings(next))}
          onRefresh={refresh}
        />
      )}
      {!settings.setUp && (
        <StarterDialog
          onDone={(chosen) =>
            run(() => api.finishSetup(chosen)).then(() => {
              if (chosen.length > 0) setNotice(`Added ${chosen.length} ${chosen.length === 1 ? "item" : "items"}. Drag one onto the timetable.`);
            })
          }
        />
      )}

      {error ? (
        <div className="toast" role="alert">
          {error}
        </div>
      ) : (
        notice && (
          <div className="toast" role="status">
            {notice}
          </div>
        )
      )}
    </div>
  );
}
