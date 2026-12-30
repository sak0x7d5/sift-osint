// The command palette's pure parts (TAURI_UI_DESIGN.md 7.8): which commands
// exist in a given context, how a query ranks them, and how the selection
// moves. CommandPalette.svelte draws the result and runs the chosen command;
// nothing here touches the DOM, the API or the router.
//
// Labels and metas can be user-derived (usernames): they are only ever
// interpolated as text by the component. Ids here are app-made and never
// reach an `id=` attribute (those come from domId()).

import type { CaseSummary, PersonSummary } from './api/types';
import type { IconName } from './icons/paths';
import type { GroupId } from './settings';
import { plural } from './format';

export const PALETTE_GROUPS = ['usernames', 'people', 'actions', 'goto', 'developer'] as const;
export type PaletteGroupId = (typeof PALETTE_GROUPS)[number];

export const GROUP_LABELS: Record<PaletteGroupId, string> = {
	usernames: 'Usernames',
	people: 'People',
	actions: 'Actions',
	goto: 'Go to',
	developer: 'Developer'
};

/** What choosing a row does. The component maps each kind to its effect. */
export type PaletteCommand =
	| { kind: 'open-record'; username: string }
	| { kind: 'open-person'; name: string }
	| { kind: 'goto'; path: string }
	| {
			kind: 'action';
			action:
				| 'new-scan'
				| 'scan-again'
				| 'export'
				| 'export-txt'
				| 'copy-links'
				| 'delete'
				| 'rebuild'
				| 'found-only'
				| 'diagnostics'
				| 'how-it-works'
				| 'play-recording';
	  };

export type PaletteItem = {
	/** Unique within one list; app-made (`user:` + name for usernames). */
	key: string;
	group: PaletteGroupId;
	label: string;
	/** Quiet text at the right: "9 found · profile built", "on night_owl". */
	meta?: string;
	/** Extra words a query also matches (lower weight than the label). */
	keywords?: readonly string[];
	/** The key or chord that does the same thing, drawn as a KeyHint. */
	keys?: readonly string[];
	icon?: IconName;
	/** A username row draws its identicon instead of an icon. */
	identicon?: string;
	/** Set when the command cannot run here: the reason, shown in the row. */
	disabled?: string;
	command: PaletteCommand;
};

export type PaletteSection = { group: PaletteGroupId; label: string; items: PaletteItem[] };

// ------------------------------------------------------------- the commands

/** The record the palette was opened over, if any. */
export type RecordContext = {
	username: string;
	/** Found accounts with a link (what Copy found links copies). */
	links: number;
	/** `analysis_counts_known`: Export JSON needs it. */
	countsKnown: boolean;
};

export type PaletteContext = {
	/** null = not on a record; undefined = on a record that is still loading. */
	record: RecordContext | null | undefined;
	dev: boolean;
	scanRunning: boolean;
	connections: boolean;
	/** Settings groups, in their order (from settings.ts). */
	settingsGroups: readonly { id: GroupId; label: string }[];
	/** Reasons shared with the record screen (record/actions.ts REASONS). */
	reasons: { build?: string; export: string };
};

export const NO_RECORD = 'Open a username’s record first.';
export const RECORD_LOADING = 'The record is still loading.';
export const NO_LINKS = 'No found account has a link to copy.';
export const SCAN_RUNNING = 'A scan is running.';

export function profileMeta(summary: CaseSummary): string {
	const found = `${summary.counts.found} found`;
	const profile =
		summary.profile === 'built' ? 'profile built' : summary.profile === 'unreadable' ? 'profile unreadable' : 'no profile';
	return `${found} · ${profile}`;
}

export function usernameItems(cases: readonly CaseSummary[]): PaletteItem[] {
	return cases.map((summary) => ({
		key: `user:${summary.username}`,
		group: 'usernames',
		label: summary.username,
		meta: profileMeta(summary),
		identicon: summary.username,
		command: { kind: 'open-record', username: summary.username }
	}));
}

/** A person is found by their name or by any of their usernames. */
export function personItems(people: readonly PersonSummary[]): PaletteItem[] {
	return people.map((person) => ({
		key: `person:${person.name}`,
		group: 'people',
		label: person.name,
		meta: `${plural(person.usernames.length, 'username')} · ${person.accounts_found} found`,
		icon: 'users',
		keywords: person.usernames,
		command: { kind: 'open-person', name: person.name }
	}));
}

export function commandItems(ctx: PaletteContext): PaletteItem[] {
	const rec = ctx.record;
	const needRecord = rec === null ? NO_RECORD : rec === undefined ? RECORD_LOADING : undefined;
	const on = rec ? `on ${rec.username}` : undefined;
	const items: PaletteItem[] = [
		{
			key: 'new-scan',
			group: 'actions',
			label: 'New scan',
			icon: 'radar',
			keys: ['Ctrl', '1'],
			keywords: ['start', 'search', 'username'],
			command: { kind: 'action', action: 'new-scan' }
		},
		{
			key: 'how-it-works',
			group: 'actions',
			label: 'How sift works',
			icon: 'info',
			keywords: ['help', 'guide', 'tour', 'walkthrough', 'start'],
			command: { kind: 'action', action: 'how-it-works' }
		},
		{
			key: 'scan-again',
			group: 'actions',
			label: 'Scan again',
			icon: 'refresh-cw',
			meta: on,
			keywords: ['rescan', 'repeat'],
			disabled: needRecord,
			command: { kind: 'action', action: 'scan-again' }
		},
		{
			key: 'export',
			group: 'actions',
			label: 'Export JSON',
			icon: 'download',
			meta: on,
			keys: ['Ctrl', 'E'],
			keywords: ['save', 'file'],
			disabled: needRecord ?? (rec && !rec.countsKnown ? ctx.reasons.export : undefined),
			command: { kind: 'action', action: 'export' }
		},
		{
			key: 'export-txt',
			group: 'actions',
			label: 'Export found links (.txt)',
			icon: 'download',
			meta: on,
			keywords: ['save', 'file', 'text', 'txt', 'urls'],
			disabled: needRecord,
			command: { kind: 'action', action: 'export-txt' }
		},
		{
			key: 'copy-links',
			group: 'actions',
			label: 'Copy found links',
			icon: 'copy',
			meta: on,
			keywords: ['clipboard', 'urls', 'accounts'],
			disabled: needRecord ?? (rec && rec.links === 0 ? NO_LINKS : undefined),
			command: { kind: 'action', action: 'copy-links' }
		},
		{
			key: 'delete',
			group: 'actions',
			label: 'Delete this username…',
			icon: 'trash',
			meta: on,
			keys: ['Delete'],
			keywords: ['remove', 'erase', 'forget'],
			disabled: needRecord,
			command: { kind: 'action', action: 'delete' }
		},
		{
			key: 'rebuild',
			group: 'actions',
			label: 'Rebuild profile',
			icon: 'rotate-ccw',
			meta: on,
			keywords: ['synthesis', 'build', 'ai'],
			disabled: needRecord ?? ctx.reasons.build,
			command: { kind: 'action', action: 'rebuild' }
		},
		{
			key: 'found-only',
			group: 'actions',
			label: 'Toggle found only',
			icon: 'filter',
			meta: on ? `Accounts ${on}` : undefined,
			keys: ['F'],
			keywords: ['filter', 'accounts', 'unresolved'],
			disabled: needRecord,
			command: { kind: 'action', action: 'found-only' }
		},
		{
			key: 'diagnostics',
			group: 'actions',
			label: 'Show diagnostics',
			icon: 'eye',
			meta: 'on Scan',
			keywords: ['log', 'debug', 'verbose', 'trace'],
			command: { kind: 'action', action: 'diagnostics' }
		},
		{ key: 'go-scan', group: 'goto', label: 'Scan', icon: 'radar', keys: ['Ctrl', '1'], command: { kind: 'goto', path: '/scan' } },
		{
			key: 'go-library',
			group: 'goto',
			label: 'Library',
			icon: 'database',
			keys: ['Ctrl', '2'],
			keywords: ['usernames', 'cases'],
			command: { kind: 'goto', path: '/library' }
		},
		{
			key: 'go-people',
			group: 'goto',
			label: 'People',
			icon: 'users',
			keys: ['Ctrl', '3'],
			keywords: ['person', 'group', 'link'],
			command: { kind: 'goto', path: '/people' }
		}
	];
	if (ctx.connections) {
		items.push({
			key: 'go-connections',
			group: 'goto',
			label: 'Connections',
			icon: 'link',
			keywords: ['shared', 'facts', 'library'],
			command: { kind: 'goto', path: '/connections' }
		});
	}
	items.push({
		key: 'go-settings',
		group: 'goto',
		label: 'Settings',
		icon: 'settings',
		keys: ['Ctrl', '4'],
		keywords: ['preferences', 'options'],
		command: { kind: 'goto', path: '/settings' }
	});
	for (const group of ctx.settingsGroups) {
		items.push({
			key: `go-settings-${group.id}`,
			group: 'goto',
			label: `Settings · ${group.label}`,
			icon: 'settings',
			command: { kind: 'goto', path: `/settings?group=${group.id}` }
		});
	}
	items.push(
		{
			key: 'go-browser',
			group: 'goto',
			label: 'Stealth browser',
			icon: 'globe',
			keywords: ['chromium', 'install', 'download'],
			command: { kind: 'goto', path: '/settings/browser' }
		},
		{
			key: 'go-model',
			group: 'goto',
			label: 'Model setup',
			icon: 'cpu',
			keywords: ['ai', 'llama', 'llm', 'endpoint'],
			command: { kind: 'goto', path: '/settings/model' }
		},
		{
			key: 'go-calibration',
			group: 'goto',
			label: 'Calibration',
			icon: 'sliders',
			keywords: ['sites', 'tiers'],
			command: { kind: 'goto', path: '/settings/calibration' }
		}
	);
	if (ctx.dev) {
		items.push({
			key: 'play-recording',
			group: 'developer',
			label: 'Play a recorded scan…',
			icon: 'play',
			meta: 'dev builds only',
			keywords: ['replay', 'recording', 'preview'],
			disabled: ctx.scanRunning ? SCAN_RUNNING : undefined,
			command: { kind: 'action', action: 'play-recording' }
		});
	}
	return items;
}

// ------------------------------------------------------------------ ranking

/** How well `needle` (already lowercased, non-empty) matches `hay`; 0 = not at all. */
export function matchScore(hay: string, needle: string): number {
	const text = hay.toLowerCase();
	if (text === needle) return 1000;
	if (text.startsWith(needle)) return 800 - Math.min(text.length - needle.length, 100);
	const at = text.indexOf(needle);
	if (at > 0) {
		const before = text.charAt(at - 1);
		const boundary = /[\s·_\-./@]/.test(before);
		return (boundary ? 600 : 400) - Math.min(at, 100);
	}
	// In order, with gaps ("nscn" → "New scan"); only for short queries, so a
	// long pasted value never walks a long label character by character twice.
	if (needle.length > 32) return 0;
	let from = 0;
	let gaps = 0;
	for (const ch of needle) {
		const next = text.indexOf(ch, from);
		if (next < 0) return 0;
		gaps += next - from;
		from = next + 1;
	}
	return Math.max(1, 200 - gaps);
}

export function itemScore(item: PaletteItem, needle: string): number {
	let best = matchScore(item.label, needle);
	for (const word of item.keywords ?? []) best = Math.max(best, matchScore(word, needle) * 0.5);
	return best;
}

/** How many usernames an empty query shows (the most recently scanned). */
export const EMPTY_QUERY_USERNAMES = 5;
/** How many usernames a query shows at most; the rest is counted. */
export const MAX_USERNAMES = 20;

export type RankedPalette = { sections: PaletteSection[]; flat: PaletteItem[]; moreUsernames: number };

/** Filter and rank. Groups keep their fixed order; inside a group the best
 * match comes first and ties keep the given order. An empty query lists
 * every command and the first few usernames. Disabled rows are ranked like
 * any other: they are listed with their reason, never hidden. */
export function rankPalette(items: readonly PaletteItem[], query: string): RankedPalette {
	const needle = query.trim().toLowerCase();
	const sections: PaletteSection[] = [];
	let moreUsernames = 0;
	for (const group of PALETTE_GROUPS) {
		const inGroup = items.filter((item) => item.group === group);
		let chosen: PaletteItem[];
		if (needle === '') {
			chosen = inGroup;
		} else {
			chosen = inGroup
				.map((item, index) => ({ item, index, score: itemScore(item, needle) }))
				.filter((entry) => entry.score > 0)
				.sort((a, b) => b.score - a.score || a.index - b.index)
				.map((entry) => entry.item);
		}
		if (group === 'usernames') {
			const cap = needle === '' ? EMPTY_QUERY_USERNAMES : MAX_USERNAMES;
			moreUsernames = Math.max(0, chosen.length - cap);
			chosen = chosen.slice(0, cap);
		}
		if (chosen.length > 0) sections.push({ group, label: GROUP_LABELS[group], items: chosen });
	}
	return { sections, flat: sections.flatMap((s) => s.items), moreUsernames };
}

export function moreUsernamesText(more: number, query: string): string {
	return query.trim() === ''
		? `${plural(more, 'more username')}: type to find one`
		: `${plural(more, 'more match', 'more matches')}: keep typing`;
}

// ---------------------------------------------------------------- selection

export type MoveKey = 'ArrowDown' | 'ArrowUp' | 'Home' | 'End' | 'PageDown' | 'PageUp';

/** The next active index for a key, over `length` rows. Arrows wrap; Home
 * and End go to the ends; Page keys jump `page` rows and stop at the ends.
 * Disabled rows can be active (a screen reader then hears the reason);
 * Enter on one does nothing. -1 when there are no rows. */
export function moveActive(current: number, key: MoveKey, length: number, page = 8): number {
	if (length <= 0) return -1;
	const at = current < 0 || current >= length ? -1 : current;
	switch (key) {
		case 'ArrowDown':
			return at < 0 ? 0 : (at + 1) % length;
		case 'ArrowUp':
			return at < 0 ? length - 1 : (at - 1 + length) % length;
		case 'Home':
			return 0;
		case 'End':
			return length - 1;
		case 'PageDown':
			return Math.min(length - 1, Math.max(at, 0) + page);
		case 'PageUp':
			return Math.max(0, at - page);
	}
}

/** The first row a fresh result list makes active: the first enabled one,
 * else the first. */
export function firstActive(flat: readonly PaletteItem[]): number {
	if (flat.length === 0) return -1;
	const enabled = flat.findIndex((item) => !item.disabled);
	return enabled >= 0 ? enabled : 0;
}

/** `/library/<name>` → the decoded username; anything else → null. */
export function recordUsernameFromPath(pathname: string): string | null {
	const match = /^\/library\/([^/]+)\/?$/.exec(pathname);
	if (!match?.[1]) return null;
	try {
		return decodeURIComponent(match[1]);
	} catch {
		return null;
	}
}
