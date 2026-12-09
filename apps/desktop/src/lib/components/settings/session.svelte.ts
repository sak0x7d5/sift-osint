// How Settings and the first run save. Inside the app the engine writes the
// real config file (`save_settings`, a merge of only the changed keys); in a
// plain browser (`npm run dev`) the mock keeps the sample settings in memory.
// There is no session-only save any more: what Settings shows after a Save is
// what is on disk, so the theme paint cache (written by `app.setSettings`
// when the settings come from the engine) always names the saved theme.

import { dataSource } from '#lib/api/client.ts';

/** How a Save is done in this build:
 * - `engine`: the engine writes the file;
 * - `mock`: a plain browser, saved to the sample settings until a reload. */
export type SaveMode = 'engine' | 'mock';

export function saveMode(): SaveMode {
	return dataSource('save_settings') === 'engine' ? 'engine' : 'mock';
}

/** Whether this whole build runs inside the app (any native command). */
export function insideApp(): boolean {
	return dataSource('app_status') === 'engine';
}

/** Apply a density to the whole window (tokens.css reads the attribute). */
export function applyDensity(density: string): void {
	if (typeof document === 'undefined') return;
	document.documentElement.dataset.density = density === 'compact' ? 'compact' : 'comfortable';
}
