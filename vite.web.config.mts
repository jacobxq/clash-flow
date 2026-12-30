import path from 'node:path'

import legacy from '@vitejs/plugin-legacy'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'
import svgr from 'vite-plugin-svgr'

const shim = (file: string) => path.resolve('./web-shims', file)

export default defineConfig({
  root: 'src',
  server: {
    port: 3000,
    proxy: {
      '/api': 'http://127.0.0.1:9098',
      '/ws': {
        target: 'ws://127.0.0.1:9098',
        ws: true,
      },
    },
  },
  plugins: [
    svgr(),
    react(),
    legacy({
      modernTargets: ['edge>=109', 'safari>=14'],
      renderLegacyChunks: false,
      modernPolyfills: true,
      additionalModernPolyfills: [
        path.resolve('./src/polyfills/matchMedia.js'),
        path.resolve('./src/polyfills/WeakRef.js'),
        path.resolve('./src/polyfills/RegExp.js'),
      ],
    }),
  ],
  build: {
    outDir: '../dist-web',
    emptyOutDir: true,
    chunkSizeWarningLimit: 4000,
  },
  resolve: {
    // Specific aliases must precede the '@' prefix alias so Vite matches them first.
    alias: [
      { find: '@tauri-apps/api/core', replacement: shim('tauri-core.ts') },
      { find: '@tauri-apps/api/event', replacement: shim('tauri-event.ts') },
      { find: '@tauri-apps/api/window', replacement: shim('tauri-window.ts') },
      {
        find: '@tauri-apps/api/webviewWindow',
        replacement: shim('tauri-webview-window.ts'),
      },
      { find: '@tauri-apps/api/app', replacement: shim('tauri-app.ts') },
      { find: '@tauri-apps/api/path', replacement: shim('tauri-path.ts') },
      {
        find: '@tauri-apps/plugin-clipboard-manager',
        replacement: shim('tauri-clipboard.ts'),
      },
      {
        find: '@tauri-apps/plugin-opener',
        replacement: shim('tauri-opener.ts'),
      },
      {
        find: '@tauri-apps/plugin-dialog',
        replacement: shim('tauri-dialog.ts'),
      },
      { find: '@tauri-apps/plugin-fs', replacement: shim('tauri-fs.ts') },
      { find: '@tauri-apps/plugin-http', replacement: shim('tauri-http.ts') },
      {
        find: '@tauri-apps/plugin-updater',
        replacement: shim('tauri-updater.ts'),
      },
      { find: 'tauri-plugin-mihomo-api', replacement: shim('mihomo-api.ts') },
      { find: '@/utils/get-system', replacement: shim('get-system.ts') },
      {
        find: '@/utils/disable-webview-shortcuts',
        replacement: shim('noop-shortcuts.ts'),
      },
      {
        find: 'monaco-editor/esm/vs/editor/editor.worker.js',
        replacement: 'monaco-editor/editor/editor.worker',
      },
      { find: '@', replacement: path.resolve('./src') },
      { find: '@root', replacement: path.resolve('.') },
    ],
  },
  define: {
    OS_PLATFORM: '"linux"',
  },
})
