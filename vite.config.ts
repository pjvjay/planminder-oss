import react from "@vitejs/plugin-react";
import { resolve } from "node:path";
import { defineConfig } from "vitest/config";

// Two pages: the planner (index.html) and the ring window (ring.html).
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { host: "127.0.0.1", port: 1420, strictPort: true },
  build: {
    target: "safari16",
    rollupOptions: {
      input: {
        main: resolve(import.meta.dirname, "index.html"),
        ring: resolve(import.meta.dirname, "ring.html"),
      },
    },
  },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
