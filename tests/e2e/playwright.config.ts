import { defineConfig, devices } from "@playwright/test";

// A port of its own, so a development instance on 8080 doesn't interfere.
const PORT = 18_080;

// The server stores what the tests create; give it a database of its own.
const DATABASE_URL = process.env.STEUERWORK_DATABASE_URL;
if (!DATABASE_URL) {
  throw new Error("Set STEUERWORK_DATABASE_URL to a PostgreSQL database for the test server.");
}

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
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "firefox", use: { ...devices["Desktop Firefox"] } },
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
  ],
  webServer: {
    command: `cargo run --locked --quiet -- serve --listen 127.0.0.1:${PORT}`,
    cwd: "../..",
    url: `http://127.0.0.1:${PORT}/`,
    env: { STEUERWORK_DATABASE_URL: DATABASE_URL },
    reuseExistingServer: false,
    // The first run compiles the binary.
    timeout: 300_000,
  },
});
