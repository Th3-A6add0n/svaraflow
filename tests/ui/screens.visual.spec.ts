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
  test.info().annotations.push({
    type: 'capture-only',
    description: 'Screenshots are reviewed by eye; there is no pixel baseline.',
  });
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

async function setMockFlag(page: Page, name: string | null): Promise<void> {
  await page.evaluate((flag) => {
    for (const key of Object.keys(localStorage)) {
      if (key.startsWith('svaraflow.mock-')) localStorage.removeItem(key);
    }
    if (flag) localStorage.setItem(`svaraflow.mock-${flag}`, '1');
  }, name);
  await page.reload();
}

async function openSilencesVisual(page: Page): Promise<void> {
  await page.getByText('Open Silences').click();
  await expect(page.getByRole('heading', { name: 'Silences · Sections' })).toBeVisible();
}

async function openCaptionsLanguageVisual(page: Page): Promise<void> {
  await page.getByText('Open Captions').click();
  await expect(page.getByRole('heading', { name: 'Captions · Sections' })).toBeVisible();
  await page.getByRole('radio', { name: 'Entire timeline' }).click();
  await page.getByRole('button', { name: 'Validate sections' }).click();
  await expect(page.getByRole('heading', { name: 'Captions · Language' })).toBeVisible();
}

async function cutSilencesVisual(page: Page): Promise<void> {
  await page.getByRole('radio', { name: 'Entire timeline' }).click();
  await page.getByRole('button', { name: 'Validate sections' }).click();
  await expect(page.getByRole('heading', { name: 'Silences · Settings' })).toBeVisible();
  await expect(page.getByText(/will be removed/)).toBeVisible();
  await page.getByRole('button', { name: 'Cut silences' }).click();
  await expect(page.getByRole('heading', { name: 'Cutting silences' })).toBeVisible();
}

test('dialog, progress and D15 state captures', async ({ page }) => {
  test.info().annotations.push({
    type: 'capture-only',
    description: 'Screenshots are reviewed by eye; there is no pixel baseline.',
  });
  await completeFirstRun(page);
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'What are we fixing today?' })).toBeVisible();

  await page.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await page.getByRole('button', { name: 'Manage packs' }).click();
  await expect(page.getByRole('heading', { name: 'Language packs' })).toBeVisible();
  await page.getByText(/Licence · Apache-2.0/).click();
  await capture(page, 'packs-licence');

  await setMockFlag(page, 'slow');
  await page.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await page.getByRole('button', { name: 'Manage packs' }).click();
  const global = page.locator('section', {
    has: page.getByRole('heading', { name: 'Global' }),
  });
  await global.getByRole('button', { name: 'Download' }).click();
  await page.waitForTimeout(250);
  await capture(page, 'packs-progress');
  await global.getByRole('button', { name: 'Cancel' }).click();

  await setMockFlag(page, 'slow');
  await openCaptionsLanguageVisual(page);
  await page.getByRole('button', { name: /Transcribe/ }).click();
  await expect(page.getByRole('heading', { name: 'Captions · Transcribing' })).toBeVisible();
  await capture(page, 'captions-transcribing');
  await expect(page.getByRole('heading', { name: 'Captions · Settings' })).toBeVisible({ timeout: 8000 });

  await setMockFlag(page, 'language-question');
  await openCaptionsLanguageVisual(page);
  await page.getByRole('button', { name: /Transcribe/ }).click();
  await expect(page.getByRole('heading', { name: 'Which language is this?' })).toBeVisible();
  await capture(page, 'captions-language-question');

  await setMockFlag(page, 'gpu-fallback');
  await openCaptionsLanguageVisual(page);
  await page.getByRole('button', { name: /Transcribe/ }).click();
  await expect(page.getByRole('heading', { name: 'Captions · Settings' })).toBeVisible({ timeout: 8000 });
  await capture(page, 'captions-gpu-fallback');

  await setMockFlag(page, 'guard-fired');
  await openCaptionsLanguageVisual(page);
  await page.getByRole('button', { name: /Transcribe/ }).click();
  await expect(page.getByRole('heading', { name: 'Captions · Settings' })).toBeVisible({ timeout: 8000 });
  await capture(page, 'captions-guard-fired');

  await setMockFlag(page, 'damaged-pack');
  await openCaptionsLanguageVisual(page);
  await page.getByRole('button', { name: /Transcribe/ }).click();
  await expect(page.getByText(/missing language pack/i).first()).toBeVisible();
  await capture(page, 'state-model-missing');

  await setMockFlag(page, 'disconnected');
  await expect(page.getByText(/Open Premiere Pro or DaVinci Resolve/)).toBeVisible();
  await capture(page, 'state-no-host');

  await setMockFlag(page, 'no-sequence');
  await openSilencesVisual(page);
  await capture(page, 'state-no-sequence');

  await setMockFlag(page, 'empty-scope');
  await openSilencesVisual(page);
  await page.getByRole('radio', { name: 'Entire timeline' }).click();
  await expect(page.getByText(/at least one audio track/)).toBeVisible();
  await capture(page, 'state-empty-scope');

  await setMockFlag(page, 'no-tracks');
  await openSilencesVisual(page);
  await capture(page, 'state-no-tracks');

  await setMockFlag(page, null);
  await openSilencesVisual(page);
  await capture(page, 'state-locked-tracks');

  await setMockFlag(page, 'backup-failed');
  await openSilencesVisual(page);
  await cutSilencesVisual(page);
  await expect(page.getByText(/backup could not be created/)).toBeVisible({ timeout: 5000 });
  await capture(page, 'state-backup-failed');

  await setMockFlag(page, 'disk-low');
  await openSilencesVisual(page);
  await cutSilencesVisual(page);
  await expect(page.getByText(/Disk space is low/)).toBeVisible({ timeout: 5000 });
  await capture(page, 'state-disk-low');

  await setMockFlag(page, 'bridge-lost');
  await openSilencesVisual(page);
  await cutSilencesVisual(page);
  await expect(page.getByText(/disconnected mid-run/)).toBeVisible({ timeout: 5000 });
  await capture(page, 'state-bridge-lost');
});
