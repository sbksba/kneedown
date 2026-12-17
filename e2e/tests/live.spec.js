// Live: a phone replays a ride as live, the pits and someone close follow it.
const { test, expect } = require('@playwright/test');
const path = require('path');
const { open, examples } = require('./helpers');

test('phone → pits → someone close, until the session ends', async ({ page, browser }) => {
  test.setTimeout(90_000);
  const errors = await open(page);
  await page.getByRole('button', { name: /my track day/i }).click();
  const live = page.locator('.live-td');
  await live.locator('select').selectOption('30');
  await live.locator('input[type=file]').setInputFiles(path.join(examples, 'phone-1hz.gpx'));
  await page.locator('.pit-share button').first().click();
  const pitLink = await page.locator('.pit-link').first().getAttribute('href');
  const room = new URL(pitLink, 'http://x').searchParams.get('pit');
  expect(room).toBeTruthy();

  const others = await browser.newContext();
  const pits = await others.newPage();
  await open(pits, `/?pit=${room}`);
  const slot = pits.locator('.pit-slot').first();
  await expect(slot).toBeVisible();
  await expect(slot).toContainText(/lap/i, { timeout: 20_000 });

  const close = await others.newPage();
  await open(close, `/?follow=${room}`);
  const state = close.locator('.follow-state');
  await expect(state).toHaveClass(/riding/, { timeout: 20_000 });

  // Stop after one full lap: with no lap, nothing is saved and the room
  // closes at once ("stopped sharing" instead of "session over").
  await expect(close.locator('.follow')).toContainText(/best \d/, { timeout: 30_000 });
  await page.getByRole('button', { name: /stop and save/i }).click();
  await expect(state).not.toHaveClass(/riding/, { timeout: 20_000 });
  await expect(state).toContainText(/session over/i);
  expect(errors).toEqual([]);
  await others.close();
});
