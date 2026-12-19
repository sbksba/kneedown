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

/**
 * The page tab whose text matches `name`. The header tabs show on a
 * computer, the bottom tab bar on a phone: take the one on screen.
 */
function tab(page, name) {
  return page.locator('nav.tabs button:visible, nav.tabbar button:visible', { hasText: name });
}

/** Go to "My track day" and import one example file. */
async function importSession(page, file) {
  await tab(page, /my track day/i).click();
  await page.locator('.trackday-intro input[type=file]').setInputFiles(path.join(examples, file));
  // the new session opens at once
  await expect(page.locator('.session-head')).toBeVisible();
}

/** Go back from a session to the list of sessions. */
async function backToList(page) {
  await page.locator('.session-head button.back').click();
  await expect(page.locator('.session-list')).toBeVisible();
}

module.exports = { open, importSession, backToList, tab, examples };
