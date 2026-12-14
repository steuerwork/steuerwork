import { defineConfig, devices } from "@playwright/test";

// A port of its own, so a development instance on 8080 doesn't interfere.
const PORT = 18_080;

// The server stores what the tests create; give it a database of its own.
const DATABASE_URL = process.env.STEUERWORK_DATABASE_URL;
if (!DATABASE_URL) {
  throw new Error("Set STEUERWORK_DATABASE_URL to a PostgreSQL database for the test server.");
}

// The test server's first-run setup accepts this code instead of a random
// one; auth.setup.ts uses it on a fresh database.
export const SETUP_CODE = "E2E0-TEST-0000-0000";

// Where the signed-in session of auth.setup.ts is kept for all tests.
export const SESSION_FILE = "test-results/.auth/session.json";

const signedIn = { storageState: SESSION_FILE };

export default defineConfig({
  testDir: ".",
  forbidOnly: !!process.env.CI,
  retries: 0,
  reporter: process.env.CI ? "list" : "line",
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    locale: "de-DE",
    serviceWorkers: "block",
    trace: "retain-on-failure",
  },
  projects: [
    // Signs in once (setting up the account on a fresh database).
    { name: "setup", testMatch: /auth\.setup\.ts/, use: { ...devices["Desktop Chrome"] } },
    { name: "chromium", use: { ...devices["Desktop Chrome"], ...signedIn }, dependencies: ["setup"] },
    { name: "firefox", use: { ...devices["Desktop Firefox"], ...signedIn }, dependencies: ["setup"] },
    { name: "webkit", use: { ...devices["Desktop Safari"], ...signedIn }, dependencies: ["setup"] },
  ],
  webServer: {
    command: `cargo run --locked --quiet -- serve --listen 127.0.0.1:${PORT}`,
    cwd: "../..",
    url: `http://127.0.0.1:${PORT}/readyz`,
    env: { STEUERWORK_DATABASE_URL: DATABASE_URL, STEUERWORK_SETUP_CODE: SETUP_CODE },
    reuseExistingServer: false,
    // The first run compiles the binary.
    timeout: 300_000,
  },
});
