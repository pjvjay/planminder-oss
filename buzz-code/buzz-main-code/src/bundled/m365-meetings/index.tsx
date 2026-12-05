import { isTauri } from "@tauri-apps/api/core";
import type { PluginModule } from "../../plugins/api";
import { MeetingAlertsPage } from "./MeetingAlertsPage";
import { MeetingJoinCard } from "./MeetingJoinCard";
import { meetingProvider } from "./meeting-links";
import { openWisprFlow } from "./note-taker";

export const inject = ["pages", "relay", "conversation", "host"];
export const apply: PluginModule["apply"] = (ctx) => {
  const relay = ctx.relay;
  ctx.pages.register({
    id: "m365-meeting-alerts",
    title: "Meeting alerts",
    layout: "workspace",
    primary: true,
    component: () => <MeetingAlertsPage relay={relay} />,
  });
  const openNoteTaker = () =>
    openWisprFlow({
      // Called as a method so the host binds this plugin's declared commands.
      runCommand: (id) => ctx.host.runCommand(id),
      desktop: isTauri(),
      userAgent: navigator.userAgent,
    });
  ctx.conversation.registerLinkPreview({
    id: "meeting-join",
    title: "Join meeting",
    matches: (url) => meetingProvider(url) !== null,
    // Claim meeting links ahead of any generic web card.
    order: 0,
    component: ({ url }) => (
      <MeetingJoinCard url={url} openNoteTaker={openNoteTaker} />
    ),
  });
};
