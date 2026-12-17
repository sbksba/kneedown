// MotoGP analysis on the demo data: page, languages, circuit map.
const { test, expect } = require('@playwright/test');
const { open } = require('./helpers');

test('opens on the demo Grand Prix', async ({ page }) => {
  const errors = await open(page);
  await expect(page.locator('select').nth(1)).toContainText('Demo Grand Prix');
  await expect(page.getByText("1'53.525").first()).toBeVisible();
  await expect(page.locator('svg.map .track-base')).toBeVisible();
  expect(errors).toEqual([]);
});

test('keeps the chosen language after a reload', async ({ page }) => {
  await open(page);
  await page.getByRole('button', { name: 'FR', exact: true }).click();
  await expect(page.getByRole('button', { name: /ma journée/i })).toBeVisible();
  await page.goto('/');
  await expect(page.getByRole('button', { name: /ma journée/i })).toBeVisible();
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
