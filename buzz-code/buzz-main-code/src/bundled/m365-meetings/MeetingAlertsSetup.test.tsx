// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import type { ChannelSummary, Profile } from "../../features/relay/contracts";
import type { ProfileQueries } from "../../features/relay/profile-directory";
import { createWorkflowFixture, fixtureChannel } from "../workflows/fixtures";
import { MeetingAlertsSetup } from "./MeetingAlertsSetup";

afterEach(cleanup);

function profileQueries(
  initial: ReadonlyMap<string, Profile> = new Map(),
): ProfileQueries {
  return {
    snapshot: () => initial,
    subscribe: () => () => {},
    ensure: async () => {},
  } as unknown as ProfileQueries;
}

const channels: readonly ChannelSummary[] = [
  { id: fixtureChannel, name: "general" },
];

async function createThroughForm(
  fixture = createWorkflowFixture(),
  onClose = vi.fn(),
) {
  const user = userEvent.setup();
  render(
    <MeetingAlertsSetup
      capability={fixture.capability}
      channels={channels}
      profiles={profileQueries()}
      onClose={onClose}
    />,
  );
  await user.click(screen.getByRole("combobox", { name: "Choose a channel" }));
  await user.click(await screen.findByRole("option", { name: "general" }));
  await user.click(screen.getByRole("button", { name: "Create workflow" }));
  return { user, fixture, onClose };
}

it("saves an enabled webhook workflow for the chosen channel, then walks secret → instructions", async () => {
  const { user, fixture, onClose } = await createThroughForm();

  expect(fixture.calls.save).toBe(1);
  const input = fixture.input();
  expect(input?.channelId).toBe(fixtureChannel);
  expect(input?.existing).toBeUndefined();
  expect(input?.yaml).toContain("on: webhook");
  expect(input?.yaml).not.toContain("enabled: false");
  expect(screen.getByRole("status")).toHaveTextContent(/Saving/);

  act(() => fixture.finish("succeeded", true, "one-time-secret"));

  // The reused one-time dialog took the secret and shows it with the hook URL.
  expect(await screen.findByText("Webhook ready")).toBeInTheDocument();
  expect(screen.getByTestId("webhook-url")).toHaveTextContent(
    "https://relay.example.test/hooks/66666666-6666-4666-8666-666666666666",
  );
  await user.click(
    screen.getByRole("button", { name: "Reveal webhook secret" }),
  );
  expect(screen.getByTestId("webhook-secret")).toHaveTextContent(
    "one-time-secret",
  );
  await user.click(screen.getByRole("button", { name: "Continue" }));

  expect(await screen.findByText("Finish in Power Automate")).toBeVisible();
  expect(screen.getByText(/X-Webhook-Secret/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Done" }));
  expect(onClose).toHaveBeenCalledTimes(1);
});

it("returns to the form with the relay's error on rejection and allows a retry", async () => {
  const { user, fixture } = await createThroughForm();

  act(() => fixture.finish("rejected"));

  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Fixture conflict",
  );
  expect(screen.getByLabelText("Workflow name")).toBeEnabled();
  await user.click(screen.getByRole("button", { name: "Create workflow" }));
  expect(fixture.calls.save).toBe(2);
});

it("tells the user to check Workflows when the save response is lost", async () => {
  const onClose = vi.fn();
  const { user, fixture } = await createThroughForm(
    createWorkflowFixture(),
    onClose,
  );

  act(() => fixture.finish("unknown"));

  expect(await screen.findByRole("alert")).toHaveTextContent(
    /save response was lost/,
  );
  await user.click(screen.getByRole("button", { name: "Got it" }));
  expect(onClose).toHaveBeenCalledTimes(1);
});

it("skips straight to the instructions when no secret was held", async () => {
  const { fixture } = await createThroughForm();

  act(() => fixture.finish("succeeded"));

  expect(await screen.findByText("Finish in Power Automate")).toBeVisible();
  expect(screen.queryByText("Webhook ready")).toBeNull();
});

it("blocks an empty alert message before submitting anything", async () => {
  const user = userEvent.setup();
  const fixture = createWorkflowFixture();
  render(
    <MeetingAlertsSetup
      capability={fixture.capability}
      channels={channels}
      profiles={profileQueries()}
      onClose={vi.fn()}
    />,
  );
  await user.click(screen.getByRole("combobox", { name: "Choose a channel" }));
  await user.click(await screen.findByRole("option", { name: "general" }));
  await user.clear(screen.getByLabelText("Alert message"));
  await user.click(screen.getByRole("button", { name: "Create workflow" }));
  expect(screen.getByRole("alert")).toHaveTextContent(/message/);
  expect(fixture.calls.save).toBe(0);
});
