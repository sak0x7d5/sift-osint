// The status dock's three lights (TAURI_UI_DESIGN.md 7.0), worked out from
// `app_status` alone (one source, so the dock and the Scan screen can never
// disagree). Each item is drawn as its own icon, lit by `light`; the state is
// never colour alone: the full `sentence` (which opens with the state) is the
// tooltip and the button's accessible description.

import type { AppStatus } from '#lib/api/types.ts';
import type { IconName } from '#lib/icons/paths.ts';

export type Light = 'ok' | 'warn' | 'off' | 'bad' | 'busy';
export type DockItem = { id: 'database' | 'browser' | 'model'; key: string; icon: IconName; light: Light; sentence: string };

export function dockItems(status: AppStatus | null): DockItem[] {
	if (!status) {
		return [
			{ id: 'database', key: 'Database', icon: 'database', light: 'busy', sentence: 'Database: checking.' },
			{ id: 'browser', key: 'Browser', icon: 'globe', light: 'busy', sentence: 'Stealth browser: checking.' },
			{ id: 'model', key: 'Model', icon: 'cpu', light: 'busy', sentence: 'Model: checking.' }
		];
	}
	return [databaseItem(status), browserItem(status), modelItem(status)];
}

function databaseItem(status: AppStatus): DockItem {
	const path = status.paths.database;
	const base = { id: 'database' as const, key: 'Database', icon: 'database' as const };
	switch (status.database.state) {
		case 'missing':
			return { ...base, light: 'off', sentence: `Database: none yet. The first scan creates it at ${path}.` };
		case 'unavailable':
			return {
				...base,
				light: 'bad',
				sentence: `Database unavailable: ${status.database.message ?? path}.`
			};
		default:
			return { ...base, light: 'ok', sentence: `Database ready: ${path}. Select to show it in its folder.` };
	}
}

function browserItem(status: AppStatus): DockItem {
	const base = { id: 'browser' as const, key: 'Browser', icon: 'globe' as const };
	const b = status.browser;
	// This build reports no browser state at all: it arrives with the new engine.
	if (!b) {
		return {
			...base,
			light: 'off',
			sentence: 'Stealth browser: needs the new engine. This version cannot download or use it yet.'
		};
	}
	switch (b.state) {
		case 'installed':
			return {
				...base,
				light: 'ok',
				sentence: `Stealth browser ready${b.version ? ` (version ${b.version})` : ''}.`
			};
		case 'not_installed':
			return { ...base, light: 'off', sentence: 'Stealth browser not installed. Scans use fast mode only.' };
		case 'override':
			return { ...base, light: 'ok', sentence: `Stealth browser: using your override${b.path ? ` at ${b.path}` : ''}.` };
		case 'override_missing':
			return { ...base, light: 'bad', sentence: 'Stealth browser: the override path does not exist.' };
		case 'unsupported':
			return { ...base, light: 'bad', sentence: 'Stealth browser: not available on this platform.' };
	}
}

function modelItem(status: AppStatus): DockItem {
	const base = { id: 'model' as const, key: 'Model', icon: 'cpu' as const };
	const ai = status.ai;
	if (!ai.configured) return { ...base, light: 'off', sentence: 'Model not set up. Analysis needs a local model.' };
	const name = ai.model ?? 'set up';
	if (ai.is_cloud) {
		return { ...base, light: 'warn', sentence: `Model: ${name}, a cloud provider. Profile text leaves this PC.` };
	}
	return { ...base, light: 'ok', sentence: `Model ready: ${name}${ai.base_url ? ` at ${ai.base_url}` : ''}.` };
}
