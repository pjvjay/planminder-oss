export type MeetingProvider = "teams" | "zoom" | "meet";

export const MEETING_PROVIDER_LABELS: Record<MeetingProvider, string> = {
  teams: "Microsoft Teams meeting",
  zoom: "Zoom meeting",
  meet: "Google Meet",
};

/** The service a meeting join link belongs to, or null. Exact HTTPS hosts
 * only, so lookalike hosts and links carrying credentials or ports never get
 * a Join card. */
export function meetingProvider(url: string): MeetingProvider | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (
    parsed.protocol !== "https:" ||
    parsed.username ||
    parsed.password ||
    parsed.port
  )
    return null;
  const { hostname: host, pathname: path } = parsed;
  if (
    (host === "teams.microsoft.com" &&
      (path.startsWith("/l/meetup-join/") || path.startsWith("/meet/"))) ||
    (host === "teams.live.com" && path.startsWith("/meet/"))
  )
    return "teams";
  if (
    (host === "zoom.us" || host.endsWith(".zoom.us")) &&
    /^\/[jw]\/\d+/.test(path)
  )
    return "zoom";
  if (host === "meet.google.com" && /^\/[a-z]{3}-[a-z]{4}-[a-z]{3}$/.test(path))
    return "meet";
  return null;
}
