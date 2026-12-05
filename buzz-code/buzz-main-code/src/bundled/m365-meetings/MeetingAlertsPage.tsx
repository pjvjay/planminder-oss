import { useState } from "react";
import { useChannelList, useRelayConnection } from "../../features/relay/react";
import type { RelayData } from "../../features/relay/service";
import type { RelaySession } from "../../features/relay/session";
import { CalendarIcon } from "../../shared/design-system/icons";
import { Button } from "../../shared/design-system/ui/Button";
import { EmptyState } from "../../shared/design-system/ui/EmptyState";
import { Panel } from "../../shared/design-system/ui/Panel";
import {
  PanelHeader,
  PanelHeaderLabel,
} from "../../shared/design-system/ui/PanelHeader";
import { MeetingAlertsSetup } from "./MeetingAlertsSetup";
import "./meeting-alerts.css";

export function MeetingAlertsPage({ relay }: { relay: RelayData }) {
  const connection = useRelayConnection(relay);
  return (
    <Panel aria-label="Meeting alerts">
      <div className="meeting-alerts-page text-body">
        <PanelHeader
          title={
            <PanelHeaderLabel
              title="Meeting alerts"
              icon={<CalendarIcon size="1rem" />}
            />
          }
        />
        {connection.status === "ready" ? (
          <MeetingAlertsCommunity
            key={`${connection.scope}:${connection.generation}`}
            session={connection.session}
          />
        ) : (
          <div className="meeting-alerts-state">
            <p>
              {connection.status === "connecting"
                ? "Connecting to your community…"
                : "Connect to a community to set up meeting alerts."}
            </p>
            {connection.status === "error" && (
              <>
                <p role="alert">{connection.error}</p>
                <Button onClick={() => relay.tryAgain()}>
                  Retry connection
                </Button>
              </>
            )}
          </div>
        )}
      </div>
    </Panel>
  );
}

function MeetingAlertsCommunity({ session }: { session: RelaySession }) {
  const capability = session.workflows;
  const channels = useChannelList(session.channels);
  // As on Workflows, only channels a new workflow may target; every run in an
  // archived channel would fail, so setup omits them.
  const creatable = channels.channels.filter(
    (item) => !item.huddle && !item.metadataPending && !item.archived,
  );
  const [setupOpen, setSetupOpen] = useState(false);
  const unavailable = !capability.availability.save
    ? "This connection cannot save workflows."
    : creatable.length === 0 && channels.status === "ready"
      ? "No channels are available for a new workflow."
      : undefined;
  return (
    <div className="meeting-alerts-body">
      {channels.status === "loading" && !creatable.length ? (
        <p role="status">Reading channels…</p>
      ) : channels.status === "error" && !creatable.length ? (
        <div className="meeting-alerts-state">
          <p role="alert" className="text-danger">
            {channels.error ?? "Channels could not be read."}
          </p>
          <Button onClick={() => session.channels.refreshList?.()}>
            Retry channels
          </Button>
        </div>
      ) : (
        <EmptyState
          icon={<CalendarIcon size="1.5rem" />}
          title="Post Microsoft 365 meetings into a channel"
          description={
            <>
              Buzz saves a webhook workflow that the relay runs. A Power
              Automate flow in Microsoft 365 calls its unique URL when a meeting
              is created or about to start, and the workflow posts your alert
              message to the channel.
              {unavailable ? ` ${unavailable}` : ""}
            </>
          }
          action={
            <Button
              variant="primary"
              aria-haspopup="dialog"
              disabled={!!unavailable}
              onClick={() => setSetupOpen(true)}
            >
              Set up meeting alerts
            </Button>
          }
        />
      )}
      {setupOpen && (
        <MeetingAlertsSetup
          capability={capability}
          channels={creatable}
          profiles={session.profiles}
          names={session.names}
          onClose={() => setSetupOpen(false)}
        />
      )}
    </div>
  );
}
