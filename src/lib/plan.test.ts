import { describe, expect, it } from "vitest";
import type { Activity, Block } from "../types";
import {
  drawSlot,
  layoutColumns,
  locationOf,
  placeBlock,
  plannedCount,
  realPlace,
  resizeEnd,
  resolveBlock,
  shortPlace,
  snap,
} from "./plan";
import { addDays, followToday, parseTimeInput, toDateKey, toTimeInput, weekDays } from "./time";

const slot = (startMin: number, endMin: number) => ({ startMin, endMin });

describe("placeBlock", () => {
  it("snaps a drop on an empty day to a quarter of an hour", () => {
    expect(placeBlock([], 9 * 60 + 7, 60, true)).toEqual(slot(540, 600));
    expect(placeBlock([], 9 * 60 + 8, 60, true)).toEqual(slot(555, 615));
  });

  it("moves a drop inside another block to just after it", () => {
    const taken = [slot(540, 600)];
    expect(placeBlock(taken, 570, 60, true)).toEqual(slot(600, 660));
  });

  it("skips over blocks that touch each other", () => {
    const taken = [slot(600, 660), slot(540, 600)];
    expect(placeBlock(taken, 555, 30, true)).toEqual(slot(660, 690));
  });

  it("cuts a new block short when the next one is in the way", () => {
    const taken = [slot(600, 660)];
    expect(placeBlock(taken, 540, 90, true)).toEqual(slot(540, 600));
  });

  it("refuses a moved block that does not fit, so it keeps its length", () => {
    const taken = [slot(600, 660)];
    expect(placeBlock(taken, 540, 90, false)).toBeNull();
    expect(placeBlock(taken, 540, 60, false)).toEqual(slot(540, 600));
  });

  it("says no when there is no room", () => {
    expect(placeBlock([slot(540, 600), slot(600, 660)], 595, 60, true)).toEqual(slot(660, 720));
    expect(placeBlock([slot(0, 1440)], 300, 60, true)).toBeNull();
    expect(placeBlock([slot(600, 1440)], 595, 60, true)).toBeNull();
  });

  it("keeps a block inside the day", () => {
    expect(placeBlock([], -30, 60, true)).toEqual(slot(0, 60));
    expect(placeBlock([], 23 * 60 + 30, 60, true)).toEqual(slot(1410, 1440));
    expect(placeBlock([], 2000, 60, true)).toEqual(slot(1425, 1440));
    expect(placeBlock([], 23 * 60 + 30, 60, false)).toBeNull();
  });
});

describe("resizeEnd", () => {
  it("stops at the next block and at the shortest length", () => {
    const block = slot(540, 600);
    const others = [slot(660, 720), slot(300, 360)];
    expect(resizeEnd(others, block, 632)).toBe(630);
    expect(resizeEnd(others, block, 700)).toBe(660);
    expect(resizeEnd(others, block, 500)).toBe(555);
    expect(resizeEnd([], block, 5000)).toBe(1440);
  });
});

describe("drawSlot", () => {
  it("draws downwards from the quarter hour the press was in", () => {
    expect(drawSlot([], 9 * 60 + 7, 9 * 60 + 7)).toEqual(slot(540, 555));
    expect(drawSlot([], 9 * 60 + 7, 10 * 60 + 20)).toEqual(slot(540, 630));
    expect(drawSlot([], 9 * 60 + 7, 10 * 60 + 30)).toEqual(slot(540, 630));
  });

  it("draws upwards too", () => {
    expect(drawSlot([], 10 * 60 + 5, 9 * 60 + 10)).toEqual(slot(540, 615));
    expect(drawSlot([], 10 * 60 + 5, 10 * 60 + 1)).toEqual(slot(600, 615));
  });

  it("stops at the blocks on either side", () => {
    const taken = [slot(480, 540), slot(660, 720)];
    expect(drawSlot(taken, 570, 800)).toEqual(slot(570, 660));
    expect(drawSlot(taken, 570, 300)).toEqual(slot(540, 585));
    expect(drawSlot(taken, 500, 520)).toBeNull();
    expect(drawSlot([slot(540, 555), slot(555, 600)], 554, 554)).toBeNull();
  });

  it("stays inside the day", () => {
    expect(drawSlot([], 23 * 60 + 50, 2000)).toEqual(slot(1425, 1440));
    expect(drawSlot([], 10, -500)).toEqual(slot(0, 15));
  });
});

describe("places", () => {
  const item = { id: "gym", location: " City Gym, 5 Main St " } as Activity;

  it("takes a block's own location before its item's", () => {
    expect(locationOf({ activityId: "gym", location: "" } as Block, [item])).toBe("City Gym, 5 Main St");
    expect(locationOf({ activityId: "gym", location: "Hotel gym" } as Block, [item])).toBe("Hotel gym");
    expect(locationOf({ activityId: null, location: "" } as Block, [item])).toBe("");
  });

  it("tells a place from an online meeting or a link", () => {
    expect(realPlace("  City Gym,  5 Main St ")).toBe("City Gym, 5 Main St");
    expect(realPlace("Microsoft Teams Meeting")).toBeNull();
    expect(realPlace("https://example.com/room/12")).toBeNull();
    expect(realPlace("Zoom")).toBeNull();
    expect(realPlace("   ")).toBeNull();
  });

  it("shortens an address to its first part", () => {
    expect(shortPlace("3 Park Lane, Springfield, IL")).toBe("3 Park Lane");
    expect(shortPlace("The Extraordinarily Long Named Conference Centre")).toBe("The Extraordinarily Long Na…");
  });
});

describe("layoutColumns", () => {
  const block = (id: string, startMin: number, endMin: number) => ({ id, startMin, endMin });

  it("gives a block on its own the full width", () => {
    const layout = layoutColumns([block("a", 540, 600), block("b", 600, 660)]);
    expect(layout.get("a")).toEqual({ column: 0, columns: 1 });
    expect(layout.get("b")).toEqual({ column: 0, columns: 1 });
  });

  it("puts double-booked blocks side by side", () => {
    const layout = layoutColumns([block("deep", 540, 630), block("m1", 540, 570), block("m2", 555, 600)]);
    expect(layout.get("deep")).toEqual({ column: 0, columns: 3 });
    expect(layout.get("m1")).toEqual({ column: 1, columns: 3 });
    expect(layout.get("m2")).toEqual({ column: 2, columns: 3 });
  });

  it("reuses a column that has become free and keeps separate groups apart", () => {
    const layout = layoutColumns([
      block("long", 540, 660),
      block("first", 540, 570),
      block("second", 570, 600),
      block("alone", 700, 730),
    ]);
    expect(layout.get("long")).toEqual({ column: 0, columns: 2 });
    expect(layout.get("first")).toEqual({ column: 1, columns: 2 });
    expect(layout.get("second")).toEqual({ column: 1, columns: 2 });
    expect(layout.get("alone")).toEqual({ column: 0, columns: 1 });
  });

  it("does not depend on the order it is given", () => {
    const blocks = [block("c", 560, 620), block("a", 540, 600), block("b", 540, 580)];
    expect(layoutColumns(blocks)).toEqual(layoutColumns([...blocks].reverse()));
    expect(layoutColumns([])).toEqual(new Map());
  });
});

describe("weekly targets", () => {
  const base: Block = {
    id: "1",
    date: "2026-11-23",
    startMin: 0,
    endMin: 60,
    activityId: "workout",
    title: "",
    emoji: "",
    color: "",
    muted: false,
    note: "",
    status: "planned",
    ringCount: 0,
    nextRingAt: null,
    sourceCalendar: null,
    sourceEvent: null,
    joinUrl: null,
    location: "",
    travelMin: null,
  };

  it("counts an item's blocks in the week, leaving out skipped ones", () => {
    const week = weekDays("2026-11-25", 1);
    const blocks: Block[] = [
      base,
      { ...base, id: "2", date: "2026-11-27", status: "done" },
      { ...base, id: "3", date: "2026-11-28", status: "skipped" },
      { ...base, id: "4", date: "2026-11-30" },
      { ...base, id: "5", activityId: "reading" },
    ];
    expect(plannedCount(blocks, "workout", week)).toBe(2);
    expect(plannedCount(blocks, "reading", week)).toBe(1);
  });

  it("starts the week on Monday or Sunday", () => {
    // 25 November 2026 is a Wednesday.
    expect(weekDays("2026-11-25", 1)[0]).toBe("2026-11-23");
    expect(weekDays("2026-11-25", 1)[6]).toBe("2026-11-29");
    expect(weekDays("2026-11-25", 0)[0]).toBe("2026-11-22");
    // A Sunday belongs to the week that ends on it when weeks start on Monday.
    expect(weekDays("2026-11-29", 1)[0]).toBe("2026-11-23");
    expect(weekDays("2026-11-29", 0)[0]).toBe("2026-11-29");
  });
});

describe("resolveBlock", () => {
  const workout: Activity = {
    id: "workout",
    name: "Workout",
    emoji: "🏋️",
    color: "#e8590c",
    defaultMinutes: 60,
    weeklyTarget: 3,
    muted: false,
    note: "Gym bag",
    location: "",
  };
  const block = { activityId: "workout", title: "", emoji: "", color: "", note: "" } as Block;

  it("takes name, colour and note from the prepared item", () => {
    expect(resolveBlock(block, [workout])).toMatchObject({ title: "Workout", color: "#e8590c", note: "Gym bag" });
  });

  it("uses the block's own fields for a one-off", () => {
    const oneOff = { ...block, activityId: null, title: "Dentist" } as Block;
    expect(resolveBlock(oneOff, [workout])).toMatchObject({ title: "Dentist", activity: null });
  });

  it("starts quietly when its prepared item does, whatever the block itself holds", () => {
    // The ring follows the item (AppState::resolve), so the label must too.
    expect(resolveBlock({ ...block, muted: false }, [{ ...workout, muted: true }]).muted).toBe(true);
    expect(resolveBlock({ ...block, muted: true }, [workout]).muted).toBe(false);
  });

  it("starts quietly as a one-off is set", () => {
    const oneOff = { ...block, activityId: null, title: "Dentist", muted: true } as Block;
    expect(resolveBlock(oneOff, [workout]).muted).toBe(true);
  });
});

describe("followToday", () => {
  it("moves a planner that showed today on to the new today after midnight", () => {
    expect(followToday("2026-12-03", "2026-12-03", "2026-12-04")).toBe("2026-12-04");
  });

  it("leaves a planner showing another day where it is", () => {
    expect(followToday("2026-12-10", "2026-12-03", "2026-12-04")).toBe("2026-12-10");
    expect(followToday("2026-12-01", "2026-12-03", "2026-12-04")).toBe("2026-12-01");
  });

  it("does nothing before today is first known or while it stays the same", () => {
    expect(followToday("2026-12-03", null, "2026-12-04")).toBe("2026-12-03");
    expect(followToday("2026-12-05", "2026-12-04", "2026-12-04")).toBe("2026-12-05");
  });
});

describe("small helpers", () => {
  it("snaps to the nearest step", () => {
    expect(snap(52)).toBe(45);
    expect(snap(53)).toBe(60);
    expect(snap(52, 5)).toBe(50);
  });

  it("does day arithmetic across months and years", () => {
    expect(addDays("2026-11-30", 1)).toBe("2026-12-01");
    expect(addDays("2027-01-01", -1)).toBe("2026-12-31");
    expect(toDateKey(new Date(2026, 0, 5, 23, 59))).toBe("2026-01-05");
  });

  it("reads and writes time fields", () => {
    expect(parseTimeInput("09:30")).toBe(570);
    expect(parseTimeInput("24:00")).toBe(1440);
    expect(parseTimeInput("24:30")).toBeNull();
    expect(parseTimeInput("9.30")).toBeNull();
    expect(toTimeInput(570)).toBe("09:30");
    expect(toTimeInput(1440)).toBe("23:59");
  });
});
