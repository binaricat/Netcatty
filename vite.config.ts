import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'path';
import { defineConfig, type Plugin } from 'vite';

// Custom plugin to suppress monaco-editor source map warnings
const suppressMonacoSourcemapWarning = () => ({
  name: 'suppress-monaco-sourcemap-warning',
  apply: 'serve' as const,
  configResolved(config: { logger: { warn: (msg: string, options?: { timestamp?: boolean }) => void } }) {
    const originalWarn = config.logger.warn;
    config.logger.warn = (msg: string, options?: { timestamp?: boolean }) => {
      // Suppress monaco-editor source map warnings
      if (msg.includes('monaco-editor') && msg.includes('source map')) return;
      if (msg.includes('loader.js.map')) return;
      originalWarn(msg, options);
    };
  },
});

const devContentSecurityPolicy = [
  "default-src 'self'",
  "script-src 'self' 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'",
  "worker-src 'self' blob:",
  "style-src 'self' 'unsafe-inline'",
  "font-src 'self' data:",
  "connect-src 'self' data: blob: ws: wss: https: http://localhost:5173",
  "img-src 'self' data: https:",
  "media-src 'self' blob: netcatty-media:",
].join("; ");

const devContentSecurityPolicyPlugin = () => ({
  name: 'dev-content-security-policy',
  apply: 'serve' as const,
  transformIndexHtml(html: string) {
    return html.replace(
      /content="default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; worker-src 'self' blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; connect-src 'self' data: blob: ws: wss: https:; img-src 'self' data: https:; media-src 'self' blob: netcatty-media:;"/,
      `content="${devContentSecurityPolicy}"`,
    );
  },
});

/**
 * Stale pre-bundles return 504 after git pull / npm install. Vite retries the
 * module once optimize finishes — do not full-reload the Electron window.
 * Opening the lazy AI panel pulls `ai` / streamdown; a 504 there used to flash
 * the boot splash and wipe renderer state.
 */
const warnOnOutdatedOptimizeDep = (): Plugin => ({
  name: 'warn-on-outdated-optimize-dep',
  apply: 'serve',
  configureServer(server) {
    server.middlewares.use((req, res, next) => {
      res.on('finish', () => {
        if (
          res.statusCode === 504
          && req.url?.includes('/node_modules/.vite/deps/')
        ) {
          server.config.logger.warn(
            `[vite] stale optimize dep 504 for ${req.url} (not reloading the app)`,
          );
        }
      });
      next();
    });
  },
});

const WOFF2_SOURCE_RE = /url\(\s*['"]?[^)'"]+\.woff2(?:[?#][^)'"]*)?['"]?\s*\)/i;
const TRAILING_WOFF_FALLBACK_RE = /,\s*url\(\s*['"]?[^)'"]+\.woff(?:[?#][^)'"]*)?['"]?\s*\)\s*format\(\s*['"]woff['"]\s*\)/gi;
const LEADING_WOFF_FALLBACK_RE = /url\(\s*['"]?[^)'"]+\.woff(?:[?#][^)'"]*)?['"]?\s*\)\s*format\(\s*['"]woff['"]\s*\)\s*,\s*/gi;
const FONTSOURCE_CSS_ID_RE = /(?:^|[\\/])node_modules[\\/]@fontsource[\\/].+\.css(?:\?.*)?$/i;

export function isFontsourceStylesheetId(id: string): boolean {
  return FONTSOURCE_CSS_ID_RE.test(id);
}

/**
 * Electron/Chromium always supports WOFF2; strip redundant legacy `.woff`
 * fallbacks from `@fontsource/*` stylesheets when a `.woff2` source is present
 * so Vite does not emit unused `.woff` assets into `dist/assets/`.
 */
export function stripFontsourceWoffFallbacks(css: string): string {
  return css.replace(/src\s*:[^;]+;/gi, (declaration) => {
    if (!WOFF2_SOURCE_RE.test(declaration)) {
      return declaration;
    }
    return declaration
      .replace(TRAILING_WOFF_FALLBACK_RE, '')
      .replace(LEADING_WOFF_FALLBACK_RE, '');
  });
}

const stripFontsourceWoffPlugin = (): Plugin => ({
  name: 'strip-fontsource-woff-fallbacks',
  enforce: 'pre',
  transform(code, id) {
    if (!isFontsourceStylesheetId(id) || !code.includes('.woff')) return null;
    const next = stripFontsourceWoffFallbacks(code);
    if (next === code) return null;
    return { code: next, map: null };
  },
});

const VENDOR_CHUNK_PACKAGES: Array<[chunk: string, packages: string[]]> = [
  ['vendor-radix', ['@radix-ui/']],
  ['vendor-xterm', ['@xterm/']],
  ['vendor-ai', ['ai', '@ai-sdk/', 'zod']],
];

/** Group node_modules packages into the vendor chunks; leave everything else to Rollup. */
function resolveVendorChunk(id: string): string | undefined {
  // Rollup also moves unassigned dependencies of manual-chunk modules into
  // that chunk. Vite's dynamic-import preload helper is needed by the startup
  // entry, so give it its own tiny chunk instead of letting it ride along
  // with the (lazily used) AI SDK.
  if (id.includes('vite/preload-helper')) return 'preload-helper';
  const marker = '/node_modules/';
  const index = id.lastIndexOf(marker);
  if (index < 0) return undefined;
  const packagePath = id.slice(index + marker.length);
  for (const [chunk, packages] of VENDOR_CHUNK_PACKAGES) {
    const matches = packages.some((name) => (name.endsWith('/')
      ? packagePath.startsWith(name)
      : packagePath === name || packagePath.startsWith(`${name}/`)));
    if (matches) return chunk;
  }
  return undefined;
}

export const PREBUNDLED_LOCAL_CJS_ENTRIES = [
  // Keep the renderer alias pre-bundled so dev serves ESM instead of raw CommonJS.
  '@/domain/systemManager/containerRuntime.shared.cjs',
  '@/domain/sshPublicKey.shared.cjs',
  '@/domain/ovpnParser.shared.cjs',
  '@/domain/singleChannelSshBanner.shared.cjs',
  '@/domain/terminalPromptSecurity.shared.cjs',
  '@/domain/terminalInterruptParsing.shared.cjs',
  '@/domain/programmaticCommandLog.shared.cjs',
  '@/domain/terminalLogSanitizer.shared.cjs',
  '@/domain/terminalWidthData.shared.cjs',
  '@/domain/sdkSessionIdentity.shared.cjs',
  '@/domain/totpPrompt.shared.cjs',
  '@/lib/localShell.cjs',
  '@/domain/pluginRuntimePolicy.cjs',
  '@/domain/pluginGitHubRepository.cjs',
  '@/domain/pluginPermissionDescriptions.cjs',
  '@/domain/pluginThemePack.cjs',
  '@/domain/pluginRemoteTreePolicy.cjs',
  '@/domain/pluginSemanticTree.cjs',
  '@/domain/pluginViewStylePolicy.cjs',
] as const;

/**
 * Vite's optimizeDeps cache hash only tracks lockfiles and config, not local
 * source files listed in `optimizeDeps.include`. Hashing their contents into
 * `optimizeDeps.esbuildOptions.define` ensures `git pull` or local edits to
 * shared CommonJS modules automatically invalidate stale `node_modules/.vite`
 * pre-bundles without requiring a manual `npm run dev:clean`.
 */
export function computeLocalCjsOptimizeHash(
  rootDir: string,
  entries: readonly string[] = PREBUNDLED_LOCAL_CJS_ENTRIES,
): string {
  const hash = createHash('sha256');
  for (const entry of entries) {
    const relativePath = entry.startsWith('@/') ? entry.slice(2) : entry;
    const resolvedPath = path.resolve(rootDir, relativePath);
    hash.update(entry);
    hash.update('\0');
    try {
      hash.update(fs.readFileSync(resolvedPath));
    } catch {
      hash.update('__missing__');
    }
    hash.update('\0');
  }
  return hash.digest('hex').slice(0, 16);
}

export default defineConfig(() => {
    const localCjsHash = computeLocalCjsOptimizeHash(__dirname, PREBUNDLED_LOCAL_CJS_ENTRIES);
    return {
      base: "./",
      server: {
        port: 5173,
        host: 'localhost',
        headers: {
          // Required for SharedArrayBuffer and WASM in some browsers
          'Cross-Origin-Opener-Policy': 'same-origin',
          // Use credentialless to allow loading cross-origin images (e.g. Google avatars)
          // while still enabling crossOriginIsolated.
          'Cross-Origin-Embedder-Policy': 'credentialless',
        },
        hmr: {
          overlay: true,
        },
      },
      build: {
        // The shared runtime is also required by Electron; convert it for browser builds.
        commonjsOptions: {
          include: [
            /node_modules/,
            /lib\/localShell\.cjs$/,
            /domain\/(?:ovpnParser|sshPublicKey|singleChannelSshBanner|terminalPromptSecurity|totpPrompt|terminalLogSanitizer|terminalWidthData)\.shared\.cjs$/,
            /domain\/systemManager\/containerRuntime\.shared\.cjs$/,
            /domain\/plugin(?:RuntimePolicy|PermissionDescriptions|ThemePack|RemoteTreePolicy|SemanticTree|ViewStylePolicy|GitHubRepository)\.cjs$/,
          ],
        },
        chunkSizeWarningLimit: 3000,
        target: 'esnext', // Required for top-level await in WASM modules
        sourcemap: false, // Disable source maps to avoid missing map file warnings
        // Optimize chunk splitting for faster initial load
        rollupOptions: {
          output: {
            // Vendor chunks - rarely change, can be cached aggressively.
            // Function form on purpose: the object form also moves every
            // dependency of the listed packages into the chunk, including
            // Vite's shared preload helper (the AI SDK uses import()). The
            // startup entry then imported that helper from vendor-ai and the
            // whole AI SDK chunk was preloaded and evaluated on every launch.
            manualChunks: resolveVendorChunk,
          },
        },
      },
      plugins: [suppressMonacoSourcemapWarning(), devContentSecurityPolicyPlugin(), warnOnOutdatedOptimizeDep(), stripFontsourceWoffPlugin(), tailwindcss(), react()],
      optimizeDeps: {
        exclude: [
          '@netcatty/ironrdp-wasm',
          'ironrdp-wasm',
        ],
        include: [
          ...PREBUNDLED_LOCAL_CJS_ENTRIES,
          'ai',
          '@ai-sdk/openai',
          '@ai-sdk/anthropic',
          '@ai-sdk/google',
          'streamdown',
          '@streamdown/cjk',
          'zod',
        ],
        esbuildOptions: {
          define: {
            __NETCATTY_LOCAL_CJS_HASH__: JSON.stringify(localCjsHash),
          },
        },
      },
      resolve: {
        alias: {
          '@': path.resolve(__dirname, '.'),
          // The ligatures addon pulls lru-cache's node:diagnostics_channel import
          // into the renderer bundle. Stub it; the cache never publishes metrics.
          'node:diagnostics_channel': path.resolve(__dirname, 'infrastructure/shims/nodeDiagnosticsChannel.ts'),
          'diagnostics_channel': path.resolve(__dirname, 'infrastructure/shims/nodeDiagnosticsChannel.ts'),
        }
      }
    };
});
