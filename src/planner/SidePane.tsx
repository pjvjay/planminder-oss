import type { PointerEvent as ReactPointerEvent } from "react";
import type { OnHoliday } from "../lib/holidays";
import { plannedCount, resolveBlock, shortPlace } from "../lib/plan";
import { formatDay, formatDuration, formatMinutes, formatRange } from "../lib/time";
import { TRAVEL_ICON, estimateText, needsAttention, tripFor } from "../lib/travel";
import type { Activity, AppView, Leg } from "../types";

interface Props {
  view: AppView;
  week: string[];
  /** The trips between places on this day, if travel is still worth suggesting for it. */
  legs: Leg[];
  onTravel: (blockId: string, minutes: number | null) => void;
  onOpenBlock: (blockId: string) => void;
  /** `null` is the "One-off block" card. */
  onItemPointerDown: (event: ReactPointerEvent, activity: Activity | null) => void;
  onNewItem: () => void;
  /** Meetings in the coming weeks that fall on a holiday. */
  onHoliday: OnHoliday[];
  onShowDay: (date: string) => void;
  onOpenEvent: (calendar: string, eventId: string) => void;
  onKeep: (calendar: string, eventId: string) => void;
}

/**
 * Travel to consider on the day in view: trips nobody has decided about yet,
 * and set travel times that no longer fit in front of their block.
 */
function TravelCard({ view, legs, onTravel, onOpenBlock }: Pick<Props, "view" | "legs" | "onTravel" | "onOpenBlock">) {
  const mode = view.settings.travelMode;
  const trips = legs.flatMap((leg) => {
    const block = view.blocks.find((b) => b.id === leg.blockId);
    // Only for what has not begun: afterwards there is nothing left to decide.
    return block && block.status === "planned" && needsAttention(leg, block.startMin) ? [{ leg, block }] : [];
  });
  if (trips.length === 0) return null;

  return (
    <section className="travel-card" aria-label="Travel time to consider">
      <h3>{TRAVEL_ICON[mode]} Getting there</h3>
      <ul>
        {trips.map(({ leg, block }) => {
          const look = resolveBlock(block, view.activities);
          const trip = tripFor(leg, block.startMin);
          const leave = trip ? formatMinutes(Math.max(trip.leaveMin, 0)) : "";
          const before = view.blocks.find((b) => b.id === leg.fromBlockId);
          const beforeTitle = before ? resolveBlock(before, view.activities).title : "the block before";
          return (
            <li key={leg.blockId} className={`trip${trip && trip.shortBy > 0 ? " tight" : ""}`}>
              <span className="trip-head">
                {look.emoji} {look.title} · {formatMinutes(block.startMin)}
              </span>
              {trip?.accepted ? (
                <span className="trip-text">
                  Leaving at {leave} ({trip.minutes} min) is {trip.shortBy} min before “{beforeTitle}” ends.
                </span>
              ) : (
                <span className="trip-text">
                  {estimateText(leg, mode)}
                  {trip && ` Leave by ${leave}.`}
                  {trip && trip.shortBy > 0 && (
                    <strong>
                      {" "}
                      Only {Math.max(leg.gapMin ?? 0, 0)} min are free after “{beforeTitle}”.
                    </strong>
                  )}
                </span>
              )}
              <span className="trip-actions">
                {trip && !trip.accepted && (
                  <button className="primary-button small" onClick={() => onTravel(block.id, trip.minutes)}>
                    Add {trip.minutes} min
                  </button>
                )}
                {(!trip || trip.accepted) && (
                  <button className="ghost-button small" onClick={() => onOpenBlock(block.id)}>
                    {trip ? "Change" : "Set a time"}
                  </button>
                )}
                {leg.travelMin === null && (
                  <button className="ghost-button small" onClick={() => onTravel(block.id, 0)}>
                    Not needed
                  </button>
                )}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Most meetings on holidays the card lists; the rest are counted. */
const HOLIDAY_CARD_LIMIT = 4;

/**
 * Meetings in the coming weeks that fall on a public holiday, with free
 * times to move them to. PlanMinder only reads calendars: moving a meeting
 * happens in the calendar's own app, which the button opens.
 */
function HolidayCard({ view, onHoliday, onShowDay, onOpenEvent, onKeep }: Pick<Props, "view" | "onHoliday" | "onShowDay" | "onOpenEvent" | "onKeep">) {
  if (onHoliday.length === 0) return null;
  const shown = onHoliday.slice(0, HOLIDAY_CARD_LIMIT);
  const calendarName = (key: string) => view.calendars.find((c) => c.key === key)?.name ?? "a holiday calendar";
  return (
    <section className="travel-card holiday-card" aria-label="Meetings on holidays">
      <h3>🎉 Meetings on holidays</h3>
      <ul>
        {shown.map(({ meeting, names, calendars, options }) => {
          const app = meeting.calendar.startsWith("google:") ? "Google Calendar" : "Outlook";
          return (
            <li key={`${meeting.calendar}|${meeting.eventId}`} className="trip">
              <span className="trip-head">📅 {meeting.title}</span>
              <span className="trip-text">
                <button className="link-button" onClick={() => onShowDay(meeting.date)}>
                  {formatDay(meeting.date, "medium")}
                </button>
                , {formatRange(meeting.startMin, meeting.endMin)}, is {names.join(" and ")} ({calendars.map(calendarName).join(", ")}).
              </span>
              {meeting.organizer && (
                <span className="trip-text">
                  {meeting.organizer} organizes it: ask them to move it, or propose a new time in {app}.
                </span>
              )}
              <span className="trip-text">
                {options.length > 0
                  ? "Free at the same time on:"
                  : "No working day nearby is free at the same time. Look for another time in your calendar."}
              </span>
              {options.length > 0 && (
                <span className="trip-actions">
                  {options.map((option) => (
                    <button
                      key={option.date}
                      className="ghost-button small"
                      title={`Show ${formatDay(option.date)} in the planner`}
                      onClick={() => onShowDay(option.date)}
                    >
                      {formatDay(option.date, "medium")}, {formatMinutes(option.startMin)}
                    </button>
                  ))}
                </span>
              )}
              <span className="trip-actions">
                {meeting.link && (
                  <button className="primary-button small" onClick={() => onOpenEvent(meeting.calendar, meeting.eventId)}>
                    {meeting.organizer ? `Open in ${app}` : `Move it in ${app}`}
                  </button>
                )}
                <button className="ghost-button small" title="Stop pointing this meeting out" onClick={() => onKeep(meeting.calendar, meeting.eventId)}>
                  Keep it
                </button>
              </span>
            </li>
          );
        })}
      </ul>
      {onHoliday.length > shown.length && (
        <p className="trip-text holiday-more">
          {onHoliday.length - shown.length} more after these. Keep or move these first to see them.
        </p>
      )}
    </section>
  );
}

export function SidePane(props: Props) {
  const { view, week, onItemPointerDown, onNewItem } = props;
  const travelOn = view.settings.travel;

  return (
    <aside className="sidepane">
      <h2 className="pane-title">Prepared items</h2>
      <div className="pane-body">
        <HolidayCard
          view={view}
          onHoliday={props.onHoliday}
          onShowDay={props.onShowDay}
          onOpenEvent={props.onOpenEvent}
          onKeep={props.onKeep}
        />
        <TravelCard view={view} legs={props.legs} onTravel={props.onTravel} onOpenBlock={props.onOpenBlock} />
        <p className="pane-hint">
          {view.activities.length === 0
            ? "Add the things you want to make time for, such as a workout three times a week. Then drag them onto the timetable."
            : "Drag an item onto the timetable, or drag over an empty time there to draw a block. Click an item to change it."}
        </p>
        <ul className="items">
          {view.activities.map((activity) => {
            const planned = plannedCount(view.blocks, activity.id, week);
            const target = activity.weeklyTarget;
            const place = travelOn && activity.location ? ` · 📍 ${shortPlace(activity.location)}` : "";
            return (
              <li
                key={activity.id}
                className="item"
                style={{ ["--c" as string]: activity.color }}
                onPointerDown={(event) => onItemPointerDown(event, activity)}
              >
                <span className="item-emoji">{activity.emoji}</span>
                <span className="item-text">
                  <span className="item-name">
                    {activity.name}
                    {target > 0 && <span className="item-times"> × {target}</span>}
                  </span>
                  <span className="item-meta">
                    {formatDuration(activity.defaultMinutes)}
                    {activity.muted ? " · starts quietly" : ""}
                    {place}
                  </span>
                </span>
                {target > 0 && (
                  <span
                    className={`item-week${planned >= target ? " met" : ""}`}
                    title={`${planned} of ${target} planned this week`}
                  >
                    <span className="pips" aria-hidden="true">
                      {Array.from({ length: Math.min(target, 7) }, (_, i) => (
                        <span key={i} className={i < planned ? "pip on" : "pip"} />
                      ))}
                    </span>
                    <span className="item-count">
                      {planned}/{target}
                    </span>
                  </span>
                )}
              </li>
            );
          })}
          <li className="item one-off" onPointerDown={(event) => onItemPointerDown(event, null)}>
            <span className="item-emoji">📌</span>
            <span className="item-text">
              <span className="item-name">One-off block</span>
              <span className="item-meta">For something that is not a regular item</span>
            </span>
          </li>
        </ul>
        <button className="primary-button wide" onClick={onNewItem}>
          New item
        </button>
        {view.activities.some((a) => a.weeklyTarget > 0) && (
          <p className="pane-foot">
            “× 3” is how often an item should be planned in the week of {formatDay(week[0], "short")} to{" "}
            {formatDay(week[6], "short")}. The dots fill as you plan it.
          </p>
        )}
      </div>
    </aside>
  );
}
