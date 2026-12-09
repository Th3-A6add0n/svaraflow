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
    localStorage.setItem('svaraflow.packs', JSON.stringify(['hinglish', 'global', 'silero-v6']));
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
  await page.screenshot({ path: join(out, `${name}-1280x800.png`) });
  await page.setViewportSize({ width: 960, height: 640 });
  await page.screenshot({ path: join(out, `${name}-960x640.png`) });
}

test('home, first run and packs screens', async ({ page }) => {
  await completeFirstRun(page);
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'What are we fixing today?' })).toBeVisible();
  await capture(page, 'home');

  await page.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await capture(page, 'settings');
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

  await page.addInitScript(() => {
    localStorage.setItem(
      'svaraflow.settings',
      JSON.stringify({
        schemaVersion: 1,
        reduceMotion: false,
        compute: { backend: 'auto' },
        models: { autoDownload: true, selectedPacks: ['hinglish'] },
        updateCheck: true,
        firstRunComplete: true,
        updatePromptDismissed: false,
        acknowledgedUntestedHosts: [],
      }),
    );
    localStorage.setItem('svaraflow.packs', JSON.stringify(['hinglish', 'global', 'indic', 'silero-v6']));
  });
  await page.reload();
  await page.getByText('Open Silences').click();
  await expect(page.getByRole('heading', { name: 'Silences · Sections' })).toBeVisible();
  await capture(page, 'silences-sections');
  await page.getByRole('radio', { name: 'Entire timeline' }).click();
  await page.getByRole('button', { name: 'Validate sections' }).click();
  await expect(page.getByRole('heading', { name: 'Silences · Settings' })).toBeVisible();
  await expect(page.getByText(/silences/).first()).toBeVisible();
  await capture(page, 'silences-settings');
  await page.getByRole('button', { name: 'Cut silences' }).click();
  await expect(page.getByRole('heading', { name: 'Cutting silences' })).toBeVisible();
  await capture(page, 'silences-run');
  await expect(page.getByRole('heading', { name: 'Finished' })).toBeVisible({ timeout: 5000 });
  await capture(page, 'silences-finish');
  await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click();
  await page.getByRole('button', { name: 'Back' }).click();
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(page.getByRole('heading', { name: 'What are we fixing today?' })).toBeVisible();

  await page.getByText('Open Captions').click();
  await expect(page.getByRole('heading', { name: 'Captions · Sections' })).toBeVisible();
  await capture(page, 'captions-sections');
  await page.getByRole('radio', { name: 'Entire timeline' }).click();
  await page.getByRole('button', { name: 'Validate sections' }).click();
  await expect(page.getByRole('heading', { name: 'Captions · Language' })).toBeVisible();
  await capture(page, 'captions-language');
  await page.getByRole('button', { name: /Transcribe/ }).click();
  await expect(page.getByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 })).toBeVisible();
  await capture(page, 'captions-settings');
  await page.getByRole('button', { name: 'Edit style' }).click();
  await expect(page.getByRole('dialog', { name: 'Caption style' })).toBeVisible();
  await page.waitForTimeout(400);
  await capture(page, 'style-editor');
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('button', { name: 'Position & size' }).click();
  await expect(page.getByRole('dialog', { name: 'Position and size' })).toBeVisible();
  await page.waitForTimeout(400);
  await capture(page, 'position-size');
  await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click();
  await page.getByRole('button', { name: 'Edit transcript' }).click();
  await expect(page.getByRole('dialog', { name: 'Transcript editor' })).toBeVisible();
  await page.waitForTimeout(400);
  await capture(page, 'transcript-editor');
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
});
