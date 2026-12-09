// The status dock's three lights (TAURI_UI_DESIGN.md 7.0), worked out from
// `app_status` alone (one source, so the dock and the Scan screen can never
// disagree). Each light has a WORD, never colour alone, and a full sentence
// for the tooltip and, on the collapsed rail, the accessible name.

import type { AppStatus } from '#lib/api/types.ts';

export type Light = 'ok' | 'warn' | 'off' | 'bad' | 'busy';
export type DockItem = { id: 'database' | 'browser' | 'model'; key: string; word: string; light: Light; sentence: string };

function basename(path: string): string {
	const parts = path.split(/[\\/]/);
	return parts[parts.length - 1] || path;
}

export function dockItems(status: AppStatus | null): DockItem[] {
	if (!status) {
		return [
			{ id: 'database', key: 'Database', word: 'checking', light: 'busy', sentence: 'Database: checking.' },
			{ id: 'browser', key: 'Browser', word: 'checking', light: 'busy', sentence: 'Stealth browser: checking.' },
			{ id: 'model', key: 'Model', word: 'checking', light: 'busy', sentence: 'Model: checking.' }
		];
	}
	return [databaseItem(status), browserItem(status), modelItem(status)];
}

function databaseItem(status: AppStatus): DockItem {
	const path = status.paths.database;
	const base = { id: 'database' as const, key: 'Database' };
	switch (status.database.state) {
		case 'missing':
			return { ...base, word: 'none yet', light: 'off', sentence: `Database: none yet. The first scan creates it at ${path}.` };
		case 'unavailable':
			return {
				...base,
				word: 'unavailable',
				light: 'bad',
				sentence: `Database unavailable: ${status.database.message ?? path}.`
			};
		default:
			return { ...base, word: basename(path), light: 'ok', sentence: `Database: ${path}. Select to show it in its folder.` };
	}
}

function browserItem(status: AppStatus): DockItem {
	const base = { id: 'browser' as const, key: 'Browser' };
	const b = status.browser;
	// This build reports no browser state at all: it arrives with the new engine.
	if (!b) {
		return {
			...base,
			word: 'needs new engine',
			light: 'off',
			sentence: 'Stealth browser: needs the new engine. This version cannot download or use it yet.'
		};
	}
	switch (b.state) {
		case 'installed':
			return {
				...base,
				word: b.version ? `v${b.version.split('.')[0]} ready` : 'ready',
				light: 'ok',
				sentence: `Stealth browser installed${b.version ? ` (${b.version})` : ''}.`
			};
		case 'not_installed':
			return { ...base, word: 'not installed', light: 'off', sentence: 'Stealth browser not installed. Scans use fast mode only.' };
		case 'override':
			return { ...base, word: 'override', light: 'ok', sentence: `Stealth browser: using your override${b.path ? ` at ${b.path}` : ''}.` };
		case 'override_missing':
			return { ...base, word: 'override missing', light: 'bad', sentence: 'Stealth browser: the override path does not exist.' };
		case 'unsupported':
			return { ...base, word: 'unsupported', light: 'bad', sentence: 'Stealth browser: not available on this platform.' };
	}
}

function modelItem(status: AppStatus): DockItem {
	const base = { id: 'model' as const, key: 'Model' };
	const ai = status.ai;
	if (!ai.configured) return { ...base, word: 'not set up', light: 'off', sentence: 'Model: not set up. Analysis needs a local model.' };
	const name = ai.model ?? 'set up';
	if (ai.is_cloud) {
		return { ...base, word: name, light: 'warn', sentence: `Model: ${name}, a cloud provider. Profile text leaves this PC.` };
	}
	return { ...base, word: name, light: 'ok', sentence: `Model: ${name}${ai.base_url ? ` at ${ai.base_url}` : ''}.` };
}
