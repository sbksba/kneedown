// Send a session to a friend by link, keep it, compare with it.
const { test, expect } = require('@playwright/test');
const { open, importSession, backToList } = require('./helpers');

test('a friend opens the link, keeps the session and compares', async ({ page, browser }) => {
  await open(page);
  await importSession(page, 'kneedown-session.json');
  await page.locator('.share button').nth(1).click();
  const link = page.locator('.share .pit-link');
  await expect(link).toBeVisible();
  const href = await link.getAttribute('href');
  expect(href).toMatch(/[?&]share=/);

  // The friend: another browser, with a session of their own on the same circuit.
  const friend = await browser.newContext();
  const other = await friend.newPage();
  const errors = await open(other);
  await importSession(other, 'phone-1hz.gpx');
  await other.goto(href + '&lang=en');
  const incoming = other.locator('.share-in');
  await expect(incoming).toBeVisible();
  await incoming.getByRole('button').first().click();
  await expect(other.locator('.friend-list li')).toHaveCount(1);
  // the friend compare is on the page of a session
  await other.locator('.session-list button.session-chip').first().click();

  await expect(other.locator('.cmp-pick')).toBeVisible();
  await other.locator('.cmp-pick input[type=checkbox]').first().check();
  await expect(other.locator('.cmp-scroll .laps-table').first()).toBeVisible();
  expect(errors).toEqual([]);
  await friend.close();
});

test('a changed share file is refused', async ({ page, request }) => {
  await open(page);
  await importSession(page, 'kneedown-session.json');
  await page.locator('.share button').nth(1).click();
  const href = await page.locator('.share .pit-link').getAttribute('href');
  const id = new URL(href, 'http://x').searchParams.get('share');
  const text = await (await request.get(`/api/share/${id}`)).text();
  // One digit more on a lap time: the signature no longer matches.
  const bad = text.replace(/(lap_time_ms\\":)(\d)/, (_, k, d) => k + ((+d + 1) % 10));
  expect(bad).not.toBe(text);
  await backToList(page);

  await page.locator('.trackday-intro input[type=file]').setInputFiles({
    name: 'changed.kneedown-share.json',
    mimeType: 'application/json',
    buffer: Buffer.from(bad),
  });
  await expect(page.locator('.trackday-intro .error')).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem('kneedown.friends.v1'))).toBeNull();
});
