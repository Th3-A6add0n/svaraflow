import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: '.',
  testMatch: '**/*.visual.spec.ts',
  snapshotPathTemplate: '{testDir}/../fixtures/preview/{arg}{ext}',
  timeout: 120_000,
  fullyParallel: false,
  use: {
    baseURL: 'http://127.0.0.1:1420',
    viewport: { width: 1280, height: 800 },
    colorScheme: 'dark',
    trace: 'retain-on-failure',
  },
  webServer: {
    command: 'npm run dev --workspace @svaraflow/ui -- --host 127.0.0.1',
    cwd: '../..',
    url: 'http://127.0.0.1:1420',
    reuseExistingServer: true,
    timeout: 120_000,
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
});
