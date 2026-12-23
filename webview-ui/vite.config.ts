import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { buildSync } from 'esbuild';
import * as fs from 'fs';
import * as path from 'path';
import type { Plugin, UserConfig } from 'vite';
import { defineConfig } from 'vite';

import { buildAssetIndex, buildFurnitureCatalog } from '../core/src/assets/build.ts';
import {
  decodeAllCarpets,
  decodeAllCharacters,
  decodeAllFloors,
  decodeAllFurniture,
  decodeAllWalls,
} from '../core/src/assets/loader.ts';
import { scopeCss } from './scopeCss.ts';

// ── Decoded asset cache (invalidated on file change) ─────────────────────────

interface DecodedCache {
  characters: ReturnType<typeof decodeAllCharacters> | null;
  floors: ReturnType<typeof decodeAllFloors> | null;
  walls: ReturnType<typeof decodeAllWalls> | null;
  carpets: ReturnType<typeof decodeAllCarpets> | null;
  furniture: ReturnType<typeof decodeAllFurniture> | null;
}

// ── Share viewer ──────────────────────────────────────────────────────────────

/**
 * The view-only share page is its own small bundle (xterm and a socket, no React), so a link
 * opens fast and never loads the board. It is built after Vite writes the main bundle, which
 * empties the output folder first, into `<outDir>/share-assets/` where the server serves it.
 */
function shareViewerPlugin(): Plugin {
  let outDir = path.resolve(__dirname, '../dist/webview');
  return {
    name: 'share-viewer',
    apply: 'build',
    configResolved(config) {
      outDir = path.resolve(config.root, config.build.outDir);
    },
    writeBundle() {
      buildSync({
        entryPoints: [path.resolve(__dirname, 'src/share/viewer.ts')],
        bundle: true,
        minify: true,
        format: 'iife',
        target: 'es2022',
        outfile: path.join(outDir, 'share-assets', 'viewer.js'),
        logLevel: 'silent',
      });
    },
  };
}

// ── Vite plugin ───────────────────────────────────────────────────────────────

function browserMockAssetsPlugin(): Plugin {
  const assetsDir = path.resolve(__dirname, 'public/assets');
  // Default for production builds; configResolved below rewrites this to
  // track the actual build.outDir, so vite build calls that override outDir
  // (e.g. the build-subpath integration test) still receive the JSON sidecars.
  let distAssetsDir = path.resolve(__dirname, '../dist/webview/assets');

  const cache: DecodedCache = {
    characters: null,
    floors: null,
    walls: null,
    carpets: null,
    furniture: null,
  };

  function clearCache(): void {
    cache.characters = null;
    cache.floors = null;
    cache.walls = null;
    cache.carpets = null;
    cache.furniture = null;
  }

  return {
    name: 'browser-mock-assets',
    configResolved(config) {
      distAssetsDir = path.resolve(config.root, config.build.outDir, 'assets');
    },
    configureServer(server) {
      // Strip trailing slash: '/' → '', '/sub/' → '/sub'
      const base = server.config.base.replace(/\/$/, '');

      // Catalog & index (existing)
      server.middlewares.use(`${base}/assets/furniture-catalog.json`, (_req, res) => {
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(buildFurnitureCatalog(assetsDir)));
      });
      server.middlewares.use(`${base}/assets/asset-index.json`, (_req, res) => {
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(buildAssetIndex(assetsDir)));
      });

      // Pre-decoded sprites (new — eliminates browser-side PNG decoding)
      server.middlewares.use(`${base}/assets/decoded/characters.json`, (_req, res) => {
        cache.characters ??= decodeAllCharacters(assetsDir);
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(cache.characters));
      });
      server.middlewares.use(`${base}/assets/decoded/floors.json`, (_req, res) => {
        cache.floors ??= decodeAllFloors(assetsDir);
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(cache.floors));
      });
      server.middlewares.use(`${base}/assets/decoded/walls.json`, (_req, res) => {
        cache.walls ??= decodeAllWalls(assetsDir);
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(cache.walls));
      });
      server.middlewares.use(`${base}/assets/decoded/carpets.json`, (_req, res) => {
        cache.carpets ??= decodeAllCarpets(assetsDir);
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(cache.carpets));
      });
      server.middlewares.use(`${base}/assets/decoded/furniture.json`, (_req, res) => {
        cache.furniture ??= decodeAllFurniture(assetsDir, buildFurnitureCatalog(assetsDir));
        res.setHeader('Content-Type', 'application/json');
        res.end(JSON.stringify(cache.furniture));
      });

      // Hot-reload on asset file changes (PNGs, manifests, layouts)
      server.watcher.add(assetsDir);
      server.watcher.on('change', (file) => {
        if (file.startsWith(assetsDir)) {
          console.log(`[browser-mock-assets] Asset changed: ${path.relative(assetsDir, file)}`);
          clearCache();
          server.ws.send({ type: 'full-reload' });
        }
      });
    },
    // Build output includes lightweight metadata consumed by browser runtime.
    closeBundle() {
      fs.mkdirSync(distAssetsDir, { recursive: true });

      const catalog = buildFurnitureCatalog(assetsDir);
      fs.writeFileSync(path.join(distAssetsDir, 'furniture-catalog.json'), JSON.stringify(catalog));
      fs.writeFileSync(
        path.join(distAssetsDir, 'asset-index.json'),
        JSON.stringify(buildAssetIndex(assetsDir)),
      );
    },
  };
}

/** Vite names the page after its source; a server looks for index.html. */
function orchestraIndexPlugin(): Plugin {
  return {
    name: 'orchestra-index',
    enforce: 'post',
    generateBundle(_options, bundle) {
      const page = bundle['orchestra.html'];
      if (page) page.fileName = 'index.html';
    },
  };
}

/** The Orchestra page (`--mode orchestra`): its own small bundle, served by its server from "/". */
const orchestra: UserConfig = {
  plugins: [react(), orchestraIndexPlugin()],
  // The Board's sprites and icons are not part of this page.
  publicDir: false,
  build: {
    outDir: '../dist/orchestra',
    emptyOutDir: true,
    // The server's content policy allows files, not data: urls.
    assetsInlineLimit: 0,
    rolldownOptions: { input: path.resolve(__dirname, 'orchestra.html') },
  },
  base: './',
};

/** On the canvas the conductors' parts stand among the Board's: their styles stay with them. */
function scopedOrchestraCss(): Plugin {
  return {
    name: 'scoped-orchestra-css',
    enforce: 'pre',
    transform(code, id) {
      const file = id.replace(/\\/g, '/').replace(/\?.*$/, '');
      if (!/\/src\/orchestra\/.*\.css$/.test(file) || file.endsWith('/fonts.css')) return;
      return { code: scopeCss(code, '.orchestra-ui'), map: null };
    },
  };
}

const board: UserConfig = {
  plugins: [
    scopedOrchestraCss(),
    tailwindcss(),
    react(),
    browserMockAssetsPlugin(),
    shareViewerPlugin(),
  ],
  server: {
    // Dev-only: allow reaching `vite --host` from another device on a
    // Tailscale network (Vite rejects non-localhost Host headers by default).
    allowedHosts: ['.ts.net'],
  },
  build: {
    outDir: '../dist/webview',
    emptyOutDir: true,
    // The app's server allows fonts from itself only: an inlined one would be refused.
    assetsInlineLimit: 0,
    rolldownOptions: {
      input: ['index.html', 'canvas.html'].map((page) => path.resolve(__dirname, page)),
    },
  },
  base: './',
};

export default defineConfig(({ mode }) => (mode === 'orchestra' ? orchestra : board));
