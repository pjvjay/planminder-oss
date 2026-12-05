// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { Context } from "@deepseek-ai/cordis";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { LinkPreviewRenderer } from "../../features/conversation/contracts";
import type { RelayData } from "../../features/relay/service";
import { PagesService } from "../../features/pages/service";
import { apply, inject } from ".";

afterEach(cleanup);

const idle = { status: "idle" };
const disconnected = {
  snapshot: () => idle,
  subscribe: () => () => {},
} as unknown as RelayData;

it("registers the Meeting alerts page and a Join card for meeting links only", async () => {
  const ctx = new Context();
  ctx.provide("pluginStatus", {
    isActive: () => true,
    subscribe: () => () => {},
  });
  const pages = new PagesService(ctx);
  const registerLinkPreview = vi.fn<(renderer: LinkPreviewRenderer) => void>();
  ctx.provide("relay", disconnected);
  ctx.provide("conversation", { registerLinkPreview });
  ctx.provide("host", { runCommand: vi.fn(async () => "") });
  let scope: ReturnType<Context["plugin"]> | undefined;
  try {
    scope = ctx
      .extend({
        pluginOwner: { id: "buzz.m365-meeting-alerts", revision: "bundled" },
      })
      .plugin({ inject, apply });
    await scope;
    const [page] = pages.snapshot();
    if (!page) throw new Error("The page was not registered");
    expect(page).toMatchObject({
      id: "m365-meeting-alerts",
      title: "Meeting alerts",
      layout: "workspace",
      primary: true,
    });
    const Page = page.component;
    render(<Page />);
    expect(
      screen.getByText("Connect to a community to set up meeting alerts."),
    ).toBeVisible();

    expect(registerLinkPreview).toHaveBeenCalledTimes(1);
    const card = registerLinkPreview.mock.calls[0]?.[0];
    expect(card).toMatchObject({ id: "meeting-join", order: 0 });
    expect(
      card?.matches("https://teams.microsoft.com/l/meetup-join/19%3ameeting"),
    ).toBe(true);
    expect(card?.matches("https://example.org/")).toBe(false);

    await scope.dispose();
    expect(pages.snapshot()).toEqual([]);
  } finally {
    await scope?.dispose();
    await ctx.fiber.dispose();
  }
});
