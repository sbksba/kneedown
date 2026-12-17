const path = require('path');
const { expect } = require('@playwright/test');

const examples = path.join(__dirname, '../../examples/import/trackday');

/** Open a page of the app in English and fail on any page error. */
async function open(page, url = '/') {
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  // No outside network: the weather of a session comes from Open-Meteo.
  await page.route(/open-meteo\.com/, (route) => route.abort());
  await page.goto(url + (url.includes('?') ? '&' : '?') + 'lang=en');
  // the wasm app replaces the empty body once it runs
  await expect(page.locator('header')).toBeVisible();
  return errors;
}

/** Go to "My track day" and import one example file. */
async function importSession(page, file) {
  await page.getByRole('button', { name: /my track day/i }).click();
  await page.locator('.trackday-intro input[type=file]').setInputFiles(path.join(examples, file));
  await expect(page.locator('.session-list')).toBeVisible();
}

module.exports = { open, importSession, examples };
