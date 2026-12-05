import { useState } from "react";
import { VideoConferenceIcon } from "../../shared/design-system/icons";
import { Button } from "../../shared/design-system/ui/Button";
import { MEETING_PROVIDER_LABELS, meetingProvider } from "./meeting-links";
import type { NoteTakerResult } from "./note-taker";
import styles from "./MeetingJoinCard.module.css";

const STATUS: Record<NoteTakerResult | "opening", string> = {
  opening: "Opening Wispr Flow…",
  opened: "Wispr Flow is open. Start dictating notes with your Flow shortcut.",
  failed:
    "The meeting opened, but Wispr Flow didn’t. Check that it’s installed.",
  unsupported:
    "The meeting opened. Opening Wispr Flow needs the Buzz desktop app on macOS or Windows.",
};

/** A card under a message's meeting link. Join is a real anchor, so the
 * meeting opens the way the message's own link does (the host's link handler
 * leaves external addresses to that anchor path); the same click also opens
 * the note-taker. */
export function MeetingJoinCard({
  url,
  openNoteTaker,
}: {
  url: string;
  openNoteTaker: () => Promise<NoteTakerResult>;
}) {
  const [status, setStatus] = useState<NoteTakerResult | "opening">();
  const provider = meetingProvider(url);
  if (!provider) return null;
  const join = () => {
    if (status === "opening") return;
    setStatus("opening");
    void openNoteTaker().then(setStatus, () => setStatus("failed"));
  };
  return (
    <div className={styles.card}>
      <span className={styles.icon} aria-hidden="true">
        <VideoConferenceIcon size={20} />
      </span>
      <span className={styles.copy}>
        <span className="text-label-sm">
          {MEETING_PROVIDER_LABELS[provider]}
        </span>
        <span className="text-caption text-subtle">
          Joining also opens Wispr Flow for notes.
        </span>
      </span>
      <Button
        variant="primary"
        size="sm"
        nativeButton={false}
        role="link"
        render={<a href={url} target="_blank" rel="noopener noreferrer" />}
        onClick={join}
      >
        Join meeting
      </Button>
      {status && (
        <p
          role="status"
          className={`${styles.status} text-caption ${
            status === "failed" ? "text-danger" : "text-secondary"
          }`}
        >
          {STATUS[status]}
        </p>
      )}
    </div>
  );
}
