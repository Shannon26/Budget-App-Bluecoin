import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  testIgnore:
    process.env.PAISA_E2E_HOUSEHOLD === "1"
      ? []
      : ["**/household-profile.spec.ts"],
  timeout: 60_000,
  // scripts/e2e.sh starts a fresh disposable SQLite backend for each spec.
  // Tests remain serial so direct SQLite fixture edits stay deterministic.
  fullyParallel: false,
  workers: 1,
  reporter: "list",
  use: {
    baseURL: "http://127.0.0.1:5173",
    headless: true,
    launchOptions: {
      executablePath: process.env.CHROME_PATH || "/usr/bin/google-chrome",
    },
  },
});
