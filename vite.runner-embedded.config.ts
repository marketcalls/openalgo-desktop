import path from 'path'
import { defineConfig } from 'vite'

// Desktop: the OpenScript runner the server build embeds (docs/server-build.md,
// W4): `src/runner/embedded.ts` with the driver and the engine in one classic
// script, `dist/runner-embedded.js`, which the server evaluates in QuickJS.
// Built after the app (`npm run build`), into the same `dist/`, which the
// server embeds. No DOM, no module loader: one IIFE that defines the global
// `openalgoRunner`.
export default defineConfig({
  // The app's build copies public/ already; this bundle is one file.
  publicDir: false,
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  build: {
    outDir: 'dist',
    // The app's build wrote dist/ first; keep it.
    emptyOutDir: false,
    sourcemap: false,
    // QuickJS-NG runs ES2023.
    target: 'es2022',
    lib: {
      entry: path.resolve(__dirname, 'src/runner/embedded.ts'),
      name: 'openalgoRunner',
      formats: ['iife'],
      fileName: () => 'runner-embedded.js',
    },
  },
})
