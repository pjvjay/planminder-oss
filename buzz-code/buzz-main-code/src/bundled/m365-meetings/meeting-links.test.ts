import { expect, it } from "vitest";
import { meetingProvider } from "./meeting-links";

it("recognises Teams, Zoom and Google Meet join links", () => {
  expect(
    meetingProvider(
      "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d",
    ),
  ).toBe("teams");
  expect(meetingProvider("https://teams.microsoft.com/meet/123456?p=abc")).toBe(
    "teams",
  );
  expect(meetingProvider("https://teams.live.com/meet/9876")).toBe("teams");
  expect(meetingProvider("https://example.zoom.us/j/81234567890?pwd=x")).toBe(
    "zoom",
  );
  expect(meetingProvider("https://zoom.us/w/81234567890")).toBe("zoom");
  expect(meetingProvider("https://meet.google.com/abc-defg-hij")).toBe("meet");
});

it("ignores lookalike hosts, other pages, credentials, ports and plain HTTP", () => {
  for (const url of [
    "https://teams.microsoft.com.example.org/l/meetup-join/x",
    "https://evilzoom.us/j/123",
    "https://teams.microsoft.com/v2/",
    "https://zoom.us/pricing",
    "https://meet.google.com/landing",
    "http://teams.microsoft.com/l/meetup-join/x",
    "https://user:pass@teams.microsoft.com/l/meetup-join/x",
    "https://teams.microsoft.com:8443/l/meetup-join/x",
    "wisprflow://",
    "not a url",
  ])
    expect(meetingProvider(url), url).toBeNull();
});
