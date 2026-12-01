import { useEffect, useMemo, useState } from "react";
import type { PointerEvent as ReactPointerEvent, RefObject } from "react";
import { layoutColumns, locationOf, resolveBlock, shortPlace, type Slot } from "../lib/plan";
import { formatDuration, formatMinutes, formatRange, minutesNow } from "../lib/time";
import { TRAVEL_BY, TRAVEL_ICON, fromText, tripFor } from "../lib/travel";
import type { Activity, Block, Leg, Status, TravelMode } from "../types";
import type { DragState } from "./App";

export const HOUR_PX = 64;
export const PX_PER_MIN = HOUR_PX / 60;

const STATUS_LABEL: Record<Status, string> = {
  planned: "",
  active: "In progress",
  done: "Done",
  skipped: "Skipped",
  missed: "Missed",
};

interface Props {
  date: string;
  isToday: boolean;
  blocks: Block[];
  activities: Activity[];
  currentBlockId: string | null;
  /** The travel feature is on: places are shown. */
  travelOn: boolean;
  /** The trips between places on this day. */
  legs: Leg[];
  /** The day is a public holiday: its names, and the meetings still on it. */
  holiday: { names: string[]; meetings: string[] } | null;
  /** Show travel time that is only suggested, not yet set. */
  suggestTravel: boolean;
  travelMode: TravelMode;
  /** A block that was drawn and is being named in its dialog. */
  draft: Slot | null;
  dragState: DragState | null;
  gridRef: RefObject<HTMLDivElement | null>;
  scrollRef: RefObject<HTMLDivElement | null>;
  onBlockPointerDown: (event: ReactPointerEvent, block: Block, minuteInBlock: number) => void;
  onResizePointerDown: (event: ReactPointerEvent, block: Block) => void;
  /** A calendar block is not dragged; a click opens it. */
  onBlockClick: (block: Block) => void;
  /** A press on empty time, at this minute of the day: the start of drawing a block. */
  onLanePointerDown: (event: ReactPointerEvent, minute: number) => void;
  onTravel: (blockId: string, minutes: number | null) => void;
}

export function Timetable(props: Props) {
  const { date, isToday, blocks, activities, currentBlockId, dragState, gridRef, scrollRef } = props;
  const [nowMin, setNowMin] = useState(() => minutesNow());

  useEffect(() => {
    const timer = window.setInterval(() => setNowMin(minutesNow()), 20_000);
    return () => window.clearInterval(timer);
  }, []);

  // Open each day near what matters: now for today, the first block or 7 am otherwise.
  useEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller) return;
    const anchor = isToday ? minutesNow() - 90 : (blocks[0]?.startMin ?? 7 * 60) - 30;
    scroller.scrollTop = Math.max(0, anchor * PX_PER_MIN);
    // Only when the day changes, not on every edit.
  }, [date]);

  // Double-booked blocks (a calendar can do that) sit side by side.
  const columns = useMemo(() => layoutColumns(blocks), [blocks]);

  const drag = dragState?.drag;
  const preview = dragState ? dragState.slot : props.draft;
  const drawing = !drag || drag.kind === "draw";
  const draggedId = drag && (drag.kind === "move" || drag.kind === "resize") ? drag.block.id : null;
  const previewColor =
    !drag || drag.kind === "draw"
      ? "var(--accent)"
      : drag.kind === "new"
        ? drag.color
        : resolveBlock(drag.block, activities).color;

  return (
    <section className="timetable" aria-label="Timetable">
      {props.holiday && (
        <div className="tt-holiday" role="note">
          <strong>🎉 {props.holiday.names.join(" and ")}</strong> · public holiday
          {props.holiday.meetings.length > 0 && (
            <span className="tt-holiday-warn">
              {" "}
              · {props.holiday.meetings.length === 1 ? "a meeting is" : `${props.holiday.meetings.length} meetings are`} still on
              this day: {props.holiday.meetings.join(", ")}
            </span>
          )}
        </div>
      )}
      <div className="tt-scroll" ref={scrollRef}>
        <div className="tt-grid" ref={gridRef} style={{ height: 24 * HOUR_PX }}>
          {Array.from({ length: 24 }, (_, hour) => (
            <div key={hour} className="tt-hour" style={{ top: hour * HOUR_PX, height: HOUR_PX }}>
              <span className="tt-hour-label">{formatMinutes(hour * 60)}</span>
            </div>
          ))}
          <div
            className="tt-lane"
            onPointerDown={(event) => {
              // Only empty time: a press on a block belongs to that block.
              if (event.target !== event.currentTarget) return;
              const top = event.currentTarget.getBoundingClientRect().top;
              props.onLanePointerDown(event, (event.clientY - top) / PX_PER_MIN);
            }}
          >
            {blocks.map((block) => {
              const look = resolveBlock(block, activities);
              const where = locationOf(block, activities);
              const fromCalendar = block.sourceCalendar !== null;
              const length = block.endMin - block.startMin;
              const height = Math.max(length * PX_PER_MIN - 2, 12);
              const place = columns.get(block.id) ?? { column: 0, columns: 1 };
              const classes = [
                "tt-block",
                `status-${block.status}`,
                length <= 30 ? "compact" : "",
                fromCalendar ? "from-calendar" : "",
                block.id === currentBlockId && isToday ? "current" : "",
                block.id === draggedId ? "lifting" : "",
              ];
              const status = STATUS_LABEL[block.status];
              return (
                <div
                  key={block.id}
                  className={classes.filter(Boolean).join(" ")}
                  style={{
                    top: block.startMin * PX_PER_MIN,
                    height,
                    left: `calc(${(place.column / place.columns) * 100}% + ${place.column > 0 ? 3 : 0}px)`,
                    width: `calc(${100 / place.columns}% - ${place.column > 0 ? 3 : 0}px)`,
                    ["--c" as string]: look.color,
                  }}
                  title={fromCalendar ? "From your calendar. Its time is changed there." : undefined}
                  onPointerDown={
                    fromCalendar
                      ? undefined
                      : (event) => {
                          const top = event.currentTarget.getBoundingClientRect().top;
                          props.onBlockPointerDown(event, block, (event.clientY - top) / PX_PER_MIN);
                        }
                  }
                  onClick={fromCalendar ? () => props.onBlockClick(block) : undefined}
                >
                  <div className="tt-block-title">
                    <span className="tt-block-emoji">{look.emoji}</span>
                    {look.title}
                    {status && <span className="tt-badge">{status}</span>}
                  </div>
                  <div className="tt-block-meta">
                    {formatRange(block.startMin, block.endMin)}
                    {props.travelOn && where && ` · 📍 ${shortPlace(where)}`}
                    {block.muted && " · starts quietly"}
                  </div>
                  {!fromCalendar && (
                    <div
                      className="tt-resize"
                      title="Drag to change the length"
                      onPointerDown={(event) => {
                        event.stopPropagation();
                        props.onResizePointerDown(event, block);
                      }}
                    />
                  )}
                </div>
              );
            })}

            {props.legs.map((leg) => {
              const block = blocks.find((b) => b.id === leg.blockId);
              const trip = block ? tripFor(leg, block.startMin) : null;
              if (!block || !trip || block.id === draggedId) return null;
              // A suggestion is for a block that has not begun; a set time stays visible.
              if (!trip.accepted && (!props.suggestTravel || block.status !== "planned")) return null;
              const place = columns.get(block.id) ?? { column: 0, columns: 1 };
              const bottom = block.startMin * PX_PER_MIN;
              const height = Math.max(trip.minutes * PX_PER_MIN - 2, 18);
              const leave = formatMinutes(Math.max(trip.leaveMin, 0));
              const about = `${trip.minutes} min ${TRAVEL_BY[props.travelMode]} ${fromText(leg)}`;
              const tight = trip.shortBy > 0 ? ` It is ${trip.shortBy} min longer than the free time before this block.` : "";
              return (
                <button
                  key={`travel-${block.id}`}
                  type="button"
                  className={`tt-travel ${trip.accepted ? "set" : "suggested"}${trip.shortBy > 0 ? " tight" : ""}`}
                  style={{
                    top: Math.max(bottom - height - 2, 0),
                    height,
                    left: `calc(${(place.column / place.columns) * 100}% + ${place.column > 0 ? 3 : 0}px)`,
                    width: `calc(${100 / place.columns}% - ${place.column > 0 ? 3 : 0}px)`,
                  }}
                  title={
                    trip.accepted
                      ? `Travel time: ${about}. Leave at ${leave}.${tight} Click to change it.`
                      : `Suggested travel time: about ${about}. Click to leave at ${leave}.${tight}`
                  }
                  onClick={() => (trip.accepted ? props.onBlockClick(block) : props.onTravel(block.id, trip.minutes))}
                >
                  {TRAVEL_ICON[props.travelMode]}{" "}
                  {trip.accepted ? `${trip.minutes} min · leave ${leave}` : `Add ${trip.minutes} min to get here?`}
                </button>
              );
            })}

            {preview && (
              <div
                className={`tt-preview${drawing ? " drawn" : ""}`}
                style={{
                  top: preview.startMin * PX_PER_MIN,
                  height: (preview.endMin - preview.startMin) * PX_PER_MIN - 2,
                  ["--c" as string]: previewColor,
                }}
              >
                {formatRange(preview.startMin, preview.endMin)}
                {drawing && ` · ${formatDuration(preview.endMin - preview.startMin)}`}
              </div>
            )}

            {isToday && (
              <div className="tt-now" style={{ top: nowMin * PX_PER_MIN }} aria-label="Current time">
                <span>{formatMinutes(nowMin)}</span>
              </div>
            )}

            {blocks.length === 0 && !preview && (
              <div className="tt-empty" style={{ top: (isToday ? Math.min(nowMin + 25, 22 * 60) : 7 * 60 + 30) * PX_PER_MIN }}>
                Nothing planned for this day yet. Drag over a time to draw a block, or drag an item from the right onto
                it.
              </div>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
