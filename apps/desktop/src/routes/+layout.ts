// SPA inside Tauri: no server rendering and no prerendering, so `load` only
// ever runs in the webview, where the Tauri APIs exist.
import { app } from '#lib/app-state.svelte.ts';

export const ssr = false;
export const prerender = false;

export async function load() {
	// Before any screen renders: the status for the footer, and the saved theme
	// (static/theme-boot.js already painted the cached one before first frame).
	await Promise.all([app.refreshStatus(), app.refreshSettings()]);
	return {};
}
