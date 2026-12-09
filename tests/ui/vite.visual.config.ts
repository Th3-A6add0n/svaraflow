import { fileURLToPath } from 'node:url';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  root: fileURLToPath(new URL('./visual', import.meta.url)),
  plugins: [react()],
  server: {
    port: 1420,
    strictPort: true,
    fs: {
      allow: [fileURLToPath(new URL('../..', import.meta.url))],
    },
  },
  esbuild: {
    jsx: 'automatic',
  },
});
