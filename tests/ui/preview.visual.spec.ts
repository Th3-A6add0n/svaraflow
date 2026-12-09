import { expect, test } from '@playwright/test';

const LANGUAGES = [
  'hinglish',
  'hi',
  'bn',
  'te',
  'ta',
  'ml',
  'kn',
  'ar',
  'ur',
  'th',
  'zh',
  'ja',
  'ko',
];

test('13 script previews match their Windows goldens', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto('/preview-gallery');
  await expect(page.getByRole('heading', { name: 'Caption preview goldens' })).toBeVisible();
  for (const code of LANGUAGES) {
    await expect(page.getByTestId(`script-${code}`)).toHaveScreenshot(`${code}.png`, {
      maxDiffPixelRatio: 0.08,
    });
  }
});
