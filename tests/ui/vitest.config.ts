import { fileURLToPath } from 'node:url';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  root: fileURLToPath(new URL('.', import.meta.url)),
  plugins: [react()],
  test: {
    environment: 'jsdom',
    setupFiles: ['./setup.ts'],
    include: ['**/*.test.ts', '**/*.test.tsx'],
    css: false,
    restoreMocks: true,
    // Hosted runners can take several seconds to render and settle a flow
    // under load. Assertions are unchanged; only the per-test budget grows.
    testTimeout: 15000,
  },
});
