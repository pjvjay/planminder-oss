import { useEffect, useState, useSyncExternalStore } from "react";
import type { ChannelSummary } from "../../features/relay/contracts";
import type { IdentityNameView } from "../../features/identity-names/service";
import type { ProfileQueries } from "../../features/relay/profile-directory";
import type { WorkflowCapability } from "../../features/workflows/types";
import { writeClipboardText } from "../../shared/clipboard";
import { Button } from "../../shared/design-system/ui/Button";
import { Dialog } from "../../shared/design-system/ui/Dialog";
import { Field } from "../../shared/design-system/ui/Field";
import { Input } from "../../shared/design-system/ui/Input";
import { Textarea } from "../../shared/design-system/ui/Textarea";
import { useChannelLabels } from "../channels/useChannelLabels";
import { WorkflowChannelPicker } from "../workflows/WorkflowChannelPicker";
import { WorkflowWebhookSecretDialog } from "../workflows/WorkflowWebhookSecretDialog";
// The reused channel picker is styled by the workflows stylesheet.
import "../workflows/workflows.css";
import "./meeting-alerts.css";
import {
  DEFAULT_ALERT_MESSAGE,
  DEFAULT_ALERT_NAME,
  meetingAlertDraftError,
  meetingAlertYaml,
} from "./setup-model";

/** Creates one webhook-trigger workflow through the shared capability, hands
 * its one-time secret to the existing dialog, then shows the Power Automate
 * steps. The relay owns the hook URL, the secret and every run. */
export function MeetingAlertsSetup({
  capability,
  channels,
  profiles,
  names,
  onClose,
}: {
  capability: WorkflowCapability;
  /** Channels a new workflow may target; the page excludes archived ones. */
  channels: readonly ChannelSummary[];
  profiles: ProfileQueries;
  names?: IdentityNameView | undefined;
  onClose: () => void;
}) {
  const [channelId, setChannelId] = useState<string>();
  const [name, setName] = useState(DEFAULT_ALERT_NAME);
  const [message, setMessage] = useState(DEFAULT_ALERT_MESSAGE);
  const [formError, setFormError] = useState<string>();
  const [eventId, setEventId] = useState<string>();
  // The one-time secret is taken when the reused dialog mounts, which clears
  // `secretHeld`; latch the stage so taking it cannot unmount that dialog.
  const [secretStage, setSecretStage] = useState<
    "unresolved" | "show" | "done"
  >("unresolved");
  const [copied, setCopied] = useState(false);
  const operations = useSyncExternalStore(
    capability.operations.subscribe,
    capability.operations.snapshot,
    capability.operations.snapshot,
  );
  const operation = eventId
    ? operations.find((item) => item.eventId === eventId)
    : undefined;
  useEffect(() => {
    if (secretStage !== "unresolved" || operation?.outcome !== "succeeded")
      return;
    setSecretStage(operation.secretHeld ? "show" : "done");
  }, [secretStage, operation]);
  const channel = channels.find((item) => item.id === channelId);
  // The picker labels DMs by participant; the form's channel row matches it.
  const labelled = useChannelLabels(
    channel ? [channel] : [],
    profiles,
    names,
    channel?.channelType === "dm" ? channel.participants : undefined,
  ).channels;
  const channelLabel = labelled[0]?.name ?? channel?.name ?? "";
  const pending = operation?.outcome === "pending";

  const create = () => {
    if (!channel) return;
    const draftError = meetingAlertDraftError({ name, message });
    if (draftError) {
      setFormError(draftError);
      return;
    }
    try {
      setFormError(undefined);
      setEventId(
        capability.save({
          channelId: channel.id,
          yaml: meetingAlertYaml({ name, message }),
        }),
      );
    } catch (cause) {
      setFormError(
        cause instanceof Error
          ? cause.message
          : "The workflow could not be submitted.",
      );
    }
  };

  if (operation?.outcome === "succeeded") {
    if (secretStage === "show")
      return (
        <WorkflowWebhookSecretDialog
          workflowId={operation.workflow.id}
          hookUrl={capability.webhookUrl(operation.workflow.id)}
          take={() => capability.takeWebhookSecret(operation.eventId)}
          onContinue={() => setSecretStage("done")}
        />
      );
    if (secretStage !== "done") return null;
    const hookUrl = capability.webhookUrl(operation.workflow.id);
    const finish = () => {
      // Clear the landing notice for this completed save; the workflow itself
      // is already saved, so a failed dismissal only leaves that notice.
      void capability.operations.dismiss(operation.eventId).catch(() => {});
      onClose();
    };
    return (
      <Dialog
        open
        onOpenChange={(open) => {
          if (!open) finish();
        }}
        title="Finish in Power Automate"
        description="The workflow is saved and on. Point a Power Automate flow at its webhook to post meeting alerts."
        actions={
          <Button variant="primary" onClick={finish}>
            Done
          </Button>
        }
      >
        <div className="meeting-alerts-finish">
          <p className="text-label-sm">Webhook URL</p>
          {hookUrl ? (
            <div className="meeting-alerts-url-row">
              <code className="meeting-alerts-url text-mono-sm">{hookUrl}</code>
              <Button
                size="compact"
                onClick={() =>
                  void writeClipboardText(hookUrl).then(
                    () => setCopied(true),
                    () => setCopied(false),
                  )
                }
              >
                Copy URL
              </Button>
            </div>
          ) : (
            <p className="text-body-sm text-secondary">
              The relay’s HTTP address is unavailable from this host. Send
              requests to <code>/hooks/{operation.workflow.id}</code> on the
              relay.
            </p>
          )}
          {copied && (
            <p role="status" className="text-body-sm text-secondary">
              URL copied.
            </p>
          )}
          <ol className="meeting-alerts-steps text-body-sm">
            <li>
              In Power Automate, create a flow with the Office 365 Outlook
              trigger <strong>When an upcoming event is starting soon</strong>{" "}
              (or <strong>When a new event is created</strong>).
            </li>
            <li>
              Add an <strong>HTTP</strong> action that sends a <code>POST</code>{" "}
              to the webhook URL above, with the meeting’s join link in the body
              as <code>joinUrl</code>. The guide shows how to find it.
            </li>
            <li>
              Add two headers: <code>Content-Type: application/json</code> and{" "}
              <code>X-Webhook-Secret</code> with the secret you just copied.
              Turn on <strong>Secure inputs</strong> in the action’s settings so
              the secret stays out of run history.
            </li>
            <li>Save the flow and send a test event to confirm the alert.</li>
          </ol>
          <p className="text-body-sm text-subtle">
            Power Automate’s HTTP action needs a Premium licence, and Outlook
            triggers watch only the connected account’s calendar. Manage or
            delete this workflow on the Workflows page. For the full guide, see
            this plugin’s details in Settings → Plugins.
          </p>
        </div>
      </Dialog>
    );
  }

  const unknown = operation?.outcome === "unknown";
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Set up meeting alerts"
      description={
        unknown
          ? undefined
          : channel
            ? "Buzz saves a webhook workflow that posts your message when Power Automate calls it."
            : "Choose the channel where meeting alerts should be posted."
      }
      step={
        unknown
          ? { key: "unknown", scale: 0.95 }
          : channel
            ? { key: "form", scale: 1.05 }
            : { key: "channel", scale: 1 }
      }
      actions={
        unknown ? (
          <Button variant="primary" onClick={onClose}>
            Got it
          </Button>
        ) : channel ? (
          <>
            <Button onClick={onClose} disabled={pending}>
              Cancel
            </Button>
            <Button variant="primary" onClick={create} disabled={pending}>
              Create workflow
            </Button>
          </>
        ) : undefined
      }
    >
      {unknown ? (
        <p role="alert" className="text-body-sm">
          The save response was lost. Check the Workflows page for this
          workflow’s saved configuration before trying again; a new webhook
          secret is shown there if the save went through.
        </p>
      ) : channel ? (
        <div className="meeting-alerts-form">
          <Field label="Channel">
            <div className="meeting-alerts-channel-row">
              <span className="text-body">{channelLabel}</span>
              <Button
                size="compact"
                disabled={pending}
                onClick={() => setChannelId(undefined)}
              >
                Change
              </Button>
            </div>
          </Field>
          <Field label="Workflow name">
            <Input value={name} disabled={pending} onValueChange={setName} />
          </Field>
          <Field
            label="Alert message"
            description="Posted to the channel exactly as written, on every request from Power Automate."
          >
            <Textarea
              rows={3}
              value={message}
              disabled={pending}
              onChange={(event) => setMessage(event.currentTarget.value)}
            />
          </Field>
          {pending && (
            <p role="status" className="text-body-sm text-secondary">
              Saving… Leaving now keeps the save running; its result and
              one-time secret appear on the Workflows page.
            </p>
          )}
          {!pending && (formError || operation?.outcome === "rejected") && (
            <p role="alert" className="text-body-sm text-danger">
              {formError ??
                operation?.error ??
                "The workflow could not be saved."}
            </p>
          )}
        </div>
      ) : (
        <WorkflowChannelPicker
          channels={channels}
          profiles={profiles}
          {...(names ? { names } : {})}
          onSelect={setChannelId}
        />
      )}
    </Dialog>
  );
}
