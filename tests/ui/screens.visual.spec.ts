import { existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

function dataDir(): string {
  const configured = process.env.SVARA_DATA;
  if (configured) return configured;
  let dir = process.cwd();
  for (let depth = 0; depth < 8; depth += 1) {
    if (existsSync(join(dir, 'svara-data'))) return join(dir, 'svara-data');
    const parent = dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return resolve(process.cwd(), '..', '..', '..', 'svara-data');
}

async function completeFirstRun(page: Page): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem(
      'svaraflow.settings',
      JSON.stringify({
        schemaVersion: 1,
        reduceMotion: false,
        compute: { backend: 'auto' },
        models: { autoDownload: true, selectedPacks: ['hinglish', 'global', 'silero-v6'] },
        updateCheck: true,
        firstRunComplete: true,
        updatePromptDismissed: false,
        acknowledgedUntestedHosts: [],
      }),
    );
  });
}

async function capture(page: Page, name: string): Promise<void> {
  const out = join(dataDir(), 'bench-out', 'screens');
  mkdirSync(out, { recursive: true });
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.screenshot({ path: join(out, `${name}-1280x800.png`), fullPage: true });
  await page.setViewportSize({ width: 960, height: 640 });
  await page.screenshot({ path: join(out, `${name}-960x640.png`), fullPage: true });
}

test('home, first run and packs screens', async ({ page }) => {
  await completeFirstRun(page);
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'What are we fixing today?' })).toBeVisible();
  await capture(page, 'home');

  await page.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await page.getByRole('button', { name: 'Manage packs' }).click();
  await expect(page.getByRole('heading', { name: 'Language packs' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Hinglish' })).toBeVisible();
  await capture(page, 'packs');

  await page.addInitScript(() => {
    localStorage.setItem(
      'svaraflow.settings',
      JSON.stringify({
        schemaVersion: 1,
        reduceMotion: false,
        compute: { backend: 'auto' },
        models: { autoDownload: true, selectedPacks: [] },
        updateCheck: true,
        firstRunComplete: false,
        updatePromptDismissed: false,
        acknowledgedUntestedHosts: [],
      }),
    );
  });
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Set up SvaraFlow' })).toBeVisible();
  await capture(page, 'first-run-welcome');

  await page.getByRole('button', { name: /Continue/ }).click();
  await expect(page.getByRole('heading', { name: 'Hosts found' })).toBeVisible();
  await capture(page, 'first-run-hosts');

  await page.getByRole('button', { name: /Continue/ }).click();
  await expect(page.getByRole('heading', { name: 'Adobe Premiere Pro' })).toBeVisible();
  await capture(page, 'first-run-setup');

  await page.getByRole('button', { name: /Continue/ }).click();
  await expect(page.getByRole('heading', { name: 'Language models' })).toBeVisible();
  await capture(page, 'first-run-models');
});
