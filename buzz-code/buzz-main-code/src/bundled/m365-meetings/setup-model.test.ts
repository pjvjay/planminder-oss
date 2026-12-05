import { expect, it } from "vitest";
import { workflowYaml } from "../../features/workflows/protocol";
import { yamlToFormState } from "../workflows/workflowFormTypes";
import {
  DEFAULT_ALERT_MESSAGE,
  DEFAULT_ALERT_NAME,
  meetingAlertDraftError,
  meetingAlertYaml,
} from "./setup-model";

it("builds an enabled webhook workflow that the shared validators accept", () => {
  const yaml = meetingAlertYaml({
    name: `  ${DEFAULT_ALERT_NAME}  `,
    message: DEFAULT_ALERT_MESSAGE,
  });
  expect(() => workflowYaml(yaml)).not.toThrow();
  const parsed = yamlToFormState(yaml);
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) return;
  expect(parsed.state.name).toBe(DEFAULT_ALERT_NAME);
  expect(parsed.state.enabled).toBe(true);
  expect(parsed.state.trigger).toEqual({ on: "webhook" });
  expect(parsed.state.steps).toHaveLength(1);
  expect(parsed.state.steps[0]).toMatchObject({
    id: "announce",
    action: "send_message",
    text: DEFAULT_ALERT_MESSAGE,
  });
});

it("requires a name and a message", () => {
  expect(meetingAlertDraftError({ name: " ", message: "hi" })).toMatch(/Name/);
  expect(meetingAlertDraftError({ name: "Alerts", message: "\n" })).toMatch(
    /message/,
  );
  expect(
    meetingAlertDraftError({ name: "Alerts", message: "hi" }),
  ).toBeUndefined();
});
