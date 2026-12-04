import { fileURLToPath } from 'node:url'
import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url))

export default defineConfig(({ mode }) =>
  mode === 'daemon'
    ? {
        // The daemon's page (`sluice daemon --ui`), built into the CLI's crate, which embeds it.
        // The names are fixed because the binary serves each file at a path it knows, and the
        // page loads nothing else: no fonts, no chunks, nothing from another origin.
        root: here('./daemon'),
        publicDir: here('./daemon/public'),
        plugins: [svelte()],
        clearScreen: false,
        build: {
          target: 'es2022',
          sourcemap: false,
          outDir: here('../crates/sluice-cli/ui'),
          emptyOutDir: true,
          assetsInlineLimit: 0,
          modulePreload: false,
          rolldownOptions: {
            output: {
              entryFileNames: 'app.js',
              chunkFileNames: 'app-[name].js',
              assetFileNames: 'app[extname]',
            },
          },
        },
      }
    : {
        // Tauri serves the built files itself; in development it loads this server instead.
        plugins: [svelte()],
        clearScreen: false,
        server: { port: 5174, strictPort: true },
        build: { target: 'es2022', sourcemap: false },
      },
)
