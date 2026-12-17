// End-to-end tests. They run the built web-app (front/dist) in Chromium
// against a real motogp-api with the demo database. See e2e/README.md.
const { defineConfig, devices } = require('@playwright/test');

const PORT = 8123;
const root = `${__dirname}/..`;
const db = `${root}/target/e2e.db`;

module.exports = defineConfig({
  testDir: './tests',
  timeout: 60_000,
  // The tests share one server: pit rooms and shares are per test, so
  // they can run side by side.
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    // Same language for every test, whatever the machine says.
    locale: 'en-GB',
  },
  projects: [
    { name: 'desktop', use: { ...devices['Desktop Chrome'], ...chrome() } },
    { name: 'phone', use: { ...devices['Pixel 7'], ...chrome() } },
  ],
  webServer: {
    command:
      `rm -f ${db} && ${root}/target/debug/motogp-ingest --db ${db} demo && ` +
      `exec ${root}/target/debug/motogp-api`,
    url: `http://127.0.0.1:${PORT}/api/health`,
    reuseExistingServer: false,
    timeout: 60_000,
    env: {
      PORT: String(PORT),
      MOTOGP_DB: db,
      STATIC_DIR: `${root}/front/dist`,
      CIRCUITS_DIR: `${root}/circuits`,
      LIVE_SOURCE: 'off',
      // the live test pushes timing events like an engineer's system
      IMPORT_TOKEN: 'e2e-token-0123456789abcdef',
    },
  },
});

// CHROME_PATH: use an installed Chrome instead of Playwright's Chromium.
function chrome() {
  return process.env.CHROME_PATH
    ? { launchOptions: { executablePath: process.env.CHROME_PATH } }
    : {};
}
