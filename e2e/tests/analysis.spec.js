// MotoGP analysis on the demo data: page, languages, circuit map.
const { test, expect } = require('@playwright/test');
const { open, tab } = require('./helpers');

test('opens on the demo Grand Prix', async ({ page }) => {
  const errors = await open(page);
  await expect(page.locator('.subbar')).toContainText('Demo Grand Prix');
  await expect(page.getByText('1:53.525').first()).toBeVisible();
  await expect(page.locator('svg.map .track-base')).toBeVisible();
  expect(errors).toEqual([]);
});

test('keeps the chosen language after a reload', async ({ page }) => {
  await open(page);
  // On a phone the language buttons are on the profile page.
  if (!(await page.locator('.header-right .seg.lang').isVisible())) {
    await page.locator('button.avatar').click();
  }
  await page.getByRole('button', { name: 'FR', exact: true }).first().click();
  await expect(tab(page, /ma journée/i)).toBeVisible();
  await page.goto('/');
  await expect(tab(page, /ma journée/i)).toBeVisible();
});

test('turns and tilts the map smoothly', async ({ page }) => {
  await open(page);
  const map = page.locator('svg.map').first();
  const track = map.locator('.track-base');
  const start = await track.getAttribute('d');

  await page.getByRole('button', { name: 'ISO', exact: true }).click();
  await expect(map).toHaveClass(/\biso\b/);

  // The turn is a tween: the path takes in-between shapes, then stops.
  // Count the shapes over 0.6 s, read in the page from the click on, so a
  // slow test machine does not miss the start.
  const rotate = page.getByRole('button', { name: /rotate the map/i }).first();
  const shapes = await rotate.evaluate(
    (button) =>
      new Promise((done) => {
        const path = document.querySelector('svg.map .track-base');
        const seen = new Set();
        const t0 = performance.now();
        const step = () => {
          seen.add(path.getAttribute('d'));
          if (performance.now() - t0 < 600) requestAnimationFrame(step);
          else done([...seen]);
        };
        button.click();
        step();
      }),
  );
  // start, at least one in-between shape, end
  expect(shapes.length).toBeGreaterThan(2);
  await page.waitForTimeout(600);
  const end = await track.getAttribute('d');
  await page.waitForTimeout(200);
  expect(await track.getAttribute('d')).toBe(end);
  expect(end).not.toBe(start);
});

// The lap chart and the stints show the race as far as the map has gone.
const stintRows = (page) => page.locator('.stints-card tbody tr');
// the Laps column of a stint row: the count, with the lap range as its title
const lapsCell = (row) => row.locator('td').nth(3);
const laps = (range) => ({ title: range, count: String(range.split('–').reduce((a, b) => b - a + 1)) });
async function expectLaps(row, range) {
  const { title, count } = laps(range);
  await expect(lapsCell(row)).toHaveText(count);
  await expect(lapsCell(row)).toHaveAttribute('title', title);
}
const chartDots = (page) => page.locator('svg.chart circle.dot');

test('lap chart and stints follow the replay clock', async ({ page }) => {
  await open(page);
  // The replay opens at the end: the whole race.
  await expectLaps(stintRows(page).first(), '1–22');
  const allDots = await chartDots(page).count();
  expect(allDots).toBeGreaterThan(20);

  // Back to 4 min 30 s: about two laps done.
  await page.locator('.analysis .controls input[type=range]').fill('270000');
  await expectLaps(stintRows(page).first(), '1–2');
  await expect.poll(() => chartDots(page).count()).toBeLessThan(allDots / 5);

  // Back to the start: nothing done yet.
  await page.locator('.analysis .controls input[type=range]').fill('0');
  await expect(stintRows(page)).toHaveCount(0);
  await expect(chartDots(page)).toHaveCount(0);
});

test('in Live, the lap chart and stints show the live session', async ({ page, request }) => {
  await open(page);
  // Two laps of rider #77, not in the session on screen, pushed live.
  const lines = [
    { type: 'session', event_short: 'ITG', event_name: 'Live test', year: 2099, session: 'FP1' },
    { type: 'rider', rider_number: 77, rider_name: 'Live Rider' },
  ];
  let t = 0;
  for (let lap = 1; lap <= 2; lap++) {
    for (let sector = 1; sector <= 4; sector++) {
      t += 28_000;
      lines.push({ type: 'sector', t_ms: t, rider_number: 77, lap, sector, time_ms: 28_000 });
    }
  }
  const res = await request.post('/api/live/events', {
    headers: { authorization: 'Bearer e2e-token-0123456789abcdef' },
    data: lines.map((l) => JSON.stringify(l)).join('\n'),
  });
  expect(res.ok()).toBeTruthy();

  await page.getByRole('button', { name: 'Live', exact: true }).click();
  await expect(stintRows(page)).toHaveCount(1);
  await expect(stintRows(page).first()).toContainText('#77 Live Rider');
  await expectLaps(stintRows(page).first(), '1–2');
  // the live rider is picked for the chart: lap 1 is left out, so one dot
  await expect(chartDots(page)).toHaveCount(1);

  // Back to the replay: the whole race again.
  await page.getByRole('button', { name: 'Replay', exact: true }).click();
  await expectLaps(stintRows(page).first(), '1–22');
});
