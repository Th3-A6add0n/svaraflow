import { existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { expect, test } from '@playwright/test';

function dataDir(): string {
  const configured = process.env.SVARA_DATA;
  if (configured) return configured;
  let dir = process.cwd();
  for (let depth = 0; depth < 8; depth += 1) {
    if (existsSync(join(dir, 'svara-data'))) {
      return join(dir, 'svara-data');
    }
    const parent = dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return resolve(process.cwd(), '..', '..', '..', 'svara-data');
}

test('gallery at 1280 and 960', async ({ page }) => {
  test.info().annotations.push({
    type: 'capture-only',
    description: 'Screenshots are reviewed by eye; there is no pixel baseline.',
  });
  const out = join(dataDir(), 'bench-out', 'screens');
  mkdirSync(out, { recursive: true });

  await page.goto('/gallery');
  await expect(page.getByRole('heading', { name: 'Design system gallery' })).toBeVisible();
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.screenshot({ path: join(out, 'gallery-1280x800.png') });
  await page.screenshot({ path: join(out, 'gallery-1280x800-full.png'), fullPage: true });

  await page.setViewportSize({ width: 960, height: 640 });
  await page.screenshot({ path: join(out, 'gallery-960x640.png') });
  await page.screenshot({ path: join(out, 'gallery-960x640-full.png'), fullPage: true });
});
