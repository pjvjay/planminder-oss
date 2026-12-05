// The setup dialog's draft: a plain webhook → send_message workflow that the
// relay executes. The relay issues the hook URL and one-time secret on save.
import { formStateToYaml } from "../workflows/workflowFormTypes";

export const DEFAULT_ALERT_NAME = "M365 meeting alerts";
export const DEFAULT_ALERT_MESSAGE =
  "📅 A Microsoft 365 meeting is starting soon — check your calendar for the details and the Teams link.";

export type MeetingAlertDraft = Readonly<{ name: string; message: string }>;

export function meetingAlertDraftError(
  draft: MeetingAlertDraft,
): string | undefined {
  if (!draft.name.trim()) return "Name the workflow.";
  if (!draft.message.trim()) return "Write the message the alert posts.";
  return undefined;
}

/** The saved configuration. Enabled on creation: the hook does nothing until
 * Power Automate calls it, so there is no surprise activity to warn about. */
export function meetingAlertYaml(draft: MeetingAlertDraft): string {
  return formStateToYaml({
    name: draft.name.trim(),
    description: "Posts Microsoft 365 calendar alerts sent by Power Automate.",
    enabled: true,
    trigger: { on: "webhook" },
    steps: [{ id: "announce", action: "send_message", text: draft.message }],
  });
}
