// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import type { NoteTakerResult } from "./note-taker";
import { MeetingJoinCard } from "./MeetingJoinCard";

afterEach(cleanup);

const teams =
  "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0";

function held() {
  let resolve!: (result: NoteTakerResult) => void;
  const promise = new Promise<NoteTakerResult>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

it("joins through a real external anchor and opens the note-taker once per click", async () => {
  const user = userEvent.setup();
  const launch = held();
  const openNoteTaker = vi.fn(() => launch.promise);
  render(<MeetingJoinCard url={teams} openNoteTaker={openNoteTaker} />);

  expect(screen.getByText("Microsoft Teams meeting")).toBeVisible();
  const join = screen.getByRole("link", { name: "Join meeting" });
  // The same destination and opener path as the message's own link.
  expect(join).toHaveAttribute("href", teams);
  expect(join).toHaveAttribute("target", "_blank");
  expect(join).toHaveAttribute("rel", "noopener noreferrer");

  await user.click(join);
  expect(screen.getByRole("status")).toHaveTextContent("Opening Wispr Flow…");
  // A second click while the hand-off is in flight does not launch again.
  await user.click(join);
  expect(openNoteTaker).toHaveBeenCalledTimes(1);

  await act(async () => launch.resolve("opened"));
  expect(screen.getByRole("status")).toHaveTextContent("Wispr Flow is open");
});

it("explains a failed or unsupported hand-off without blocking the meeting", async () => {
  const user = userEvent.setup();
  const openNoteTaker = vi
    .fn<() => Promise<NoteTakerResult>>()
    .mockResolvedValueOnce("failed")
    .mockResolvedValueOnce("unsupported");
  render(<MeetingJoinCard url={teams} openNoteTaker={openNoteTaker} />);
  const join = screen.getByRole("link", { name: "Join meeting" });

  await user.click(join);
  expect(await screen.findByRole("status")).toHaveTextContent(
    /Wispr Flow didn’t/,
  );
  await user.click(join);
  expect(await screen.findByText(/needs the Buzz desktop app/)).toBeVisible();
  expect(openNoteTaker).toHaveBeenCalledTimes(2);
});

it("renders nothing for a link that is not a meeting", () => {
  const { container } = render(
    <MeetingJoinCard
      url="https://example.org/l/meetup-join/x"
      openNoteTaker={vi.fn()}
    />,
  );
  expect(container).toBeEmptyDOMElement();
});
