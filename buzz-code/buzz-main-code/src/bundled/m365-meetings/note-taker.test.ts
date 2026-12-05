import { expect, it, vi } from "vitest";
import { openWisprFlow } from "./note-taker";

const mac =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const windows =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Edg/120.0";
const linux = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15";

it("runs the platform's declared command and reports its outcome", async () => {
  const runCommand = vi.fn(async () => "");
  await expect(
    openWisprFlow({ runCommand, desktop: true, userAgent: mac }),
  ).resolves.toBe("opened");
  expect(runCommand).toHaveBeenLastCalledWith("open-wispr-flow-macos");

  await expect(
    openWisprFlow({ runCommand, desktop: true, userAgent: windows }),
  ).resolves.toBe("opened");
  expect(runCommand).toHaveBeenLastCalledWith("open-wispr-flow-windows");

  runCommand.mockResolvedValueOnce(null as unknown as string);
  await expect(
    openWisprFlow({ runCommand, desktop: true, userAgent: mac }),
  ).resolves.toBe("failed");
});

it("runs nothing outside the macOS and Windows desktop app", async () => {
  const runCommand = vi.fn(async () => "");
  await expect(
    openWisprFlow({ runCommand, desktop: true, userAgent: linux }),
  ).resolves.toBe("unsupported");
  await expect(
    openWisprFlow({ runCommand, desktop: false, userAgent: mac }),
  ).resolves.toBe("unsupported");
  expect(runCommand).not.toHaveBeenCalled();
});
