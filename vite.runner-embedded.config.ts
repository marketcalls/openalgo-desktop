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
    alias: [
      { find: '@', replacement: path.resolve(__dirname, './src') },
      // A script job here runs on its own thread, so no worker is built.
      {
        find: /^\.\/backtestWorker$/,
        replacement: path.resolve(__dirname, './src/runner/noWorker.ts'),
      },
    ],
  },
  build: {
    outDir: 'dist',
    // The app's build wrote dist/ first; keep it.
    emptyOutDir: false,
    sourcemap: false,
    // QuickJS-NG runs ES2023.
    target: 'es2022',
    rolldownOptions: {
      treeshake: {
        // The engine's own files name the app's API client for what only a page
        // does (saving a script, the chart's history). Nothing here calls it, and
        // without this it would stay for what it does when it is loaded.
        moduleSideEffects: (id) => !/[\\/](axios|src[\\/]api)[\\/]/.test(id),
      },
    },
    lib: {
      entry: path.resolve(__dirname, 'src/runner/embedded.ts'),
      name: 'openalgoRunner',
      formats: ['iife'],
      fileName: () => 'runner-embedded.js',
    },
  },
})
