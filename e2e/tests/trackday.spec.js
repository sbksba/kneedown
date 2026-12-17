// "My track day": import files, sessions kept on the device.
const { test, expect } = require('@playwright/test');
const { open, importSession } = require('./helpers');

for (const file of ['phone-1hz.gpx', 'vbox-10hz.vbo', 'kneedown-session.json']) {
  test(`imports ${file} and keeps it after a reload`, async ({ page }) => {
    const errors = await open(page);
    await importSession(page, file);
    await expect(page.locator('.laps-table').first()).toBeVisible();
    const saved = await page.evaluate(
      () => JSON.parse(localStorage.getItem('kneedown.sessions.v1') || '[]').length,
    );
    expect(saved).toBe(1);

    await page.reload();
    await page.getByRole('button', { name: /my track day/i }).click();
    await expect(page.locator('.session-list')).toBeVisible();
    expect(errors).toEqual([]);
  });
}
