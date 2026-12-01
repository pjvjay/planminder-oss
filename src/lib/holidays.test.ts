import { describe, expect, it } from "vitest";
import type { Block, Holiday, Meeting } from "../types";
import { holidaysOn, isWorkingDay, keptKey, meetingsOnHolidays, suggestTimes } from "./holidays";
import { blankBlock } from "./plan";

const holiday = (date: string, name: string, calendar = "microsoft:hol"): Holiday => ({ calendar, date, name });

function meeting(eventId: string, date: string, startMin: number, endMin: number, patch: Partial<Meeting> = {}): Meeting {
  return { calendar: "microsoft:work", eventId, title: eventId, date, startMin, endMin, link: null, organizer: null, ...patch };
}

function own(date: string, startMin: number, endMin: number, patch: Partial<Block> = {}): Block {
  return { ...blankBlock(date, { startMin, endMin }, null), title: "Mine", ...patch };
}

// Christmas 2026 is a Friday; Boxing Day the Saturday after.
const holidays = [holiday("2026-12-25", "Christmas Day"), holiday("2026-12-26", "Boxing Day"), holiday("2026-12-25", "Christmas Day", "google:hol")];
const now = { today: "2026-11-24", minute: 600 };
const until = "2027-01-22";

describe("holidays", () => {
  it("lists a day's holidays once each and knows working days", () => {
    expect(holidaysOn("2026-12-25", holidays).map((h) => h.name)).toEqual(["Christmas Day"]);
    expect(holidaysOn("2026-12-24", holidays)).toEqual([]);
    expect(isWorkingDay("2026-12-24", holidays)).toBe(true);
    expect(isWorkingDay("2026-12-25", holidays)).toBe(false);
    expect(isWorkingDay("2026-12-27", holidays)).toBe(false);
    // With a Sunday-to-Thursday week, Friday is off and Sunday is on.
    expect(isWorkingDay("2026-12-18", holidays, [0, 1, 2, 3, 4])).toBe(false);
    expect(isWorkingDay("2026-12-20", holidays, [0, 1, 2, 3, 4])).toBe(true);
  });
});

describe("suggestTimes", () => {
  const ops = meeting("ops", "2026-12-25", 660, 720);

  it("offers the same time on the nearest working day before and after", () => {
    expect(suggestTimes(ops, { meetings: [ops], blocks: [], holidays }, now, until)).toEqual([
      { date: "2026-12-24", startMin: 660, endMin: 720 },
      { date: "2026-12-28", startMin: 660, endMin: 720 },
    ]);
  });

  it("keeps to the working days in the settings", () => {
    // Monday to Wednesday only: after Christmas (a Friday) the next is Monday the 28th, before it Wednesday the 23rd.
    expect(suggestTimes(ops, { meetings: [ops], blocks: [], holidays, workingDays: [1, 2, 3] }, now, until).map((o) => o.date)).toEqual([
      "2026-12-23",
      "2026-12-28",
    ]);
  });

  it("skips days that are busy then, but not for a block that was skipped", () => {
    const meetings = [ops, meeting("sync", "2026-12-24", 690, 720)];
    const blocks = [own("2026-12-28", 600, 700), own("2026-12-29", 650, 670, { status: "skipped" })];
    expect(suggestTimes(ops, { meetings, blocks, holidays }, now, until).map((o) => o.date)).toEqual(["2026-12-23", "2026-12-29"]);
  });

  it("offers nothing in the past or past what the calendars were read for", () => {
    const soon = meeting("soon", "2026-11-25", 540, 600);
    expect(suggestTimes(soon, { meetings: [], blocks: [], holidays: [holiday("2026-11-25", "Day off")] }, now, "2026-11-25")).toEqual([]);
    // Today, but the time has gone by: the next day only.
    expect(
      suggestTimes(soon, { meetings: [], blocks: [], holidays: [holiday("2026-11-25", "Day off")] }, now, "2026-11-30").map((o) => o.date),
    ).toEqual(["2026-11-26"]);
  });
});

describe("meetingsOnHolidays", () => {
  it("finds what is still to come on a holiday, without kept ones or twins", () => {
    const meetings = [
      meeting("board", "2026-12-25", 900, 930, { organizer: "Alex Chen" }),
      meeting("ops", "2026-12-25", 660, 720),
      meeting("ops-copy", "2026-12-25", 660, 720, { calendar: "google:main", title: "ops" }),
      meeting("plain", "2026-12-24", 660, 720),
      meeting("kept", "2026-12-26", 600, 660),
      meeting("over", "2026-11-24", 480, 540),
    ];
    const found = meetingsOnHolidays(
      { meetings, holidays: [...holidays, holiday("2026-11-24", "Today off")], blocks: [], lookAheadUntil: until, kept: [keptKey(meetings[4])] },
      now,
    );
    expect(found.map((f) => [f.meeting.eventId, f.names.join(", "), f.calendars.join(", ")])).toEqual([
      ["ops", "Christmas Day", "microsoft:hol, google:hol"],
      ["board", "Christmas Day", "microsoft:hol, google:hol"],
    ]);
    // "plain" is at 11:00 on the 24th, so the earlier choice is the 23rd.
    expect(found[0].options.map((o) => o.date)).toEqual(["2026-12-23", "2026-12-28"]);
  });
});
