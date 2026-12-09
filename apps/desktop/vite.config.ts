// SvelteKit 3: there is no svelte.config.js any more. Every SvelteKit option
// is passed to the Vite plugin (https://svelte.dev/docs/kit/migrating-to-sveltekit-3).
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vitest/config';

// `vite build --mode artifact` builds the same frontend as a static multi-file
// page for hosting at a URL path nobody knows in advance (a claude.ai artifact),
// running on the browser mock API. The hash router keeps the route out of the
// server path, and relative paths keep every asset reference base-independent.
// The default (Tauri) build is untouched by this.
//
// Do not run `vite build --mode artifact` directly: the hash router rejects the
// `ssr`/`prerender` page options that src/routes/+layout.ts exports for Tauri,
// and Kit reads them from the file on disk, so no plugin can hide them. Use
// `npm run build:artifact`, which builds a staged copy with those two lines
// removed (scripts/build-artifact.mjs) and leaves src/ untouched.
export default defineConfig(({ mode }) => ({
	plugins: [
		sveltekit({
			// SPA: every route is served by one fallback page. Tauri's guide uses
			// `index.html`; with no prerendering at all there is no homepage for it to
			// clash with (the adapter docs' reason to prefer `200.html`).
			adapter:
				mode === 'artifact'
					? adapter({ pages: 'build-artifact', assets: 'build-artifact', fallback: 'index.html' })
					: adapter({ fallback: 'index.html' }),
			...(mode === 'artifact' ? {
						router: { type: 'hash' as const },
						paths: { relative: true },
						// The artifact host reserves top-level names starting with "_".
						appDir: 'app'
					} : {})
		})
	],
	// Tauri expects a fixed port, and fails rather than silently moving.
	clearScreen: false,
	server: {
		port: 5173,
		strictPort: true,
		watch: { ignored: ['**/src-tauri/**'] }
	},
	// Svelte's `mount` is client-only: under vitest (mode "test") resolve the
	// browser build, or jsdom tests get the server build and `mount` throws.
	resolve: mode === 'test' ? { conditions: ['browser'] } : undefined,
	test: {
		environment: 'jsdom',
		include: ['src/**/*.test.ts'],
		// Vitest blanks CSS by default, even `?raw` imports; the theme tests read
		// the token files and static/boot.css as text.
		css: true
	}
}));
