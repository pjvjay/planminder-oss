// Wispr Flow registers `wisprflow://`, which opens the app and brings it
// forward. It documents no deep link that starts dictation, so this hand-off
// opens the app only. The commands are fixed in manifest.json; nothing from a
// message reaches them.

export type NoteTakerResult = "opened" | "failed" | "unsupported";

export function wisprCommandFor(userAgent: string): string | undefined {
  if (/Windows/i.test(userAgent)) return "open-wispr-flow-windows";
  if (/Macintosh|Mac OS X/i.test(userAgent)) return "open-wispr-flow-macos";
  return undefined;
}

export async function openWisprFlow({
  runCommand,
  desktop,
  userAgent,
}: {
  /** `ctx.host.runCommand`: null on failure, a nonzero exit or the web build. */
  runCommand: (id: string) => Promise<string | null>;
  desktop: boolean;
  userAgent: string;
}): Promise<NoteTakerResult> {
  const command = desktop ? wisprCommandFor(userAgent) : undefined;
  if (!command) return "unsupported";
  return (await runCommand(command)) === null ? "failed" : "opened";
}
