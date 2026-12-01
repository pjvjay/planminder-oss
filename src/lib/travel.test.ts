import { describe, expect, it } from "vitest";
import type { Leg } from "../types";
import { estimateText, fromText, needsAttention, tripFor } from "./travel";

function leg(patch: Partial<Leg> = {}): Leg {
  return {
    blockId: "library",
    date: "2026-11-27",
    from: "City Gym, 5 Main St",
    to: "Riverside Library",
    fromBlockId: "gym",
    gapMin: 30,
    lookup: "known",
    estimateMin: 25,
    estimateSource: "maps",
    estimateDetail: "16 km",
    travelMin: null,
    ...patch,
  };
}

describe("tripFor", () => {
  it("suggests the estimate until the user decides", () => {
    expect(tripFor(leg(), 18 * 60 + 30)).toEqual({ minutes: 25, accepted: false, leaveMin: 18 * 60 + 5, shortBy: 0 });
  });

  it("shows the user's own time once they set one", () => {
    expect(tripFor(leg({ travelMin: 40 }), 600)).toEqual({ minutes: 40, accepted: true, leaveMin: 560, shortBy: 10 });
  });

  it("shows nothing when no travel is needed or no time is known", () => {
    expect(tripFor(leg({ travelMin: 0 }), 600)).toBeNull();
    expect(tripFor(leg({ lookup: "pending", estimateMin: null }), 600)).toBeNull();
    expect(tripFor(leg({ lookup: "unknown", estimateMin: null, travelMin: 15 }), 600)?.minutes).toBe(15);
  });

  it("says by how much a trip does not fit before the block", () => {
    expect(tripFor(leg({ gapMin: 10 }), 600)?.shortBy).toBe(15);
    expect(tripFor(leg({ gapMin: 25 }), 600)?.shortBy).toBe(0);
    // Double-booked: the block before ends after this one starts.
    expect(tripFor(leg({ gapMin: -30 }), 600)?.shortBy).toBe(25);
    // From home there is no block before it to run into.
    expect(tripFor(leg({ gapMin: null, fromBlockId: null }), 600)?.shortBy).toBe(0);
  });
});

describe("needsAttention", () => {
  it("is true for an open decision and for a set time that does not fit", () => {
    expect(needsAttention(leg(), 600)).toBe(true);
    expect(needsAttention(leg({ lookup: "pending", estimateMin: null }), 600)).toBe(true);
    expect(needsAttention(leg({ travelMin: 25 }), 600)).toBe(false);
    expect(needsAttention(leg({ travelMin: 0 }), 600)).toBe(false);
    expect(needsAttention(leg({ travelMin: 45 }), 600)).toBe(true);
  });
});

describe("wording", () => {
  it("names where the trip starts", () => {
    expect(fromText(leg())).toBe("from City Gym");
    expect(fromText(leg({ fromBlockId: null, gapMin: null, from: "12 Elm Road" }))).toBe("from home");
  });

  it("says what is known about the time", () => {
    expect(estimateText(leg(), "driving")).toBe("About 25 min by car from City Gym (16 km).");
    expect(estimateText(leg({ estimateSource: "manual", estimateDetail: "your own time" }), "walking")).toBe(
      "About 25 min on foot from City Gym (your own time).",
    );
    expect(estimateText(leg({ lookup: "pending", estimateMin: null, estimateDetail: "" }), "driving")).toBe(
      "Looking up the way from City Gym…",
    );
    expect(estimateText(leg({ lookup: "unknown", estimateMin: null, estimateDetail: "no route was found" }), "transit")).toBe(
      "No travel time was found from City Gym: no route was found.",
    );
    expect(estimateText(leg({ lookup: "off", estimateMin: null, estimateDetail: "" }), "driving")).toContain("lookups are off");
  });
});
