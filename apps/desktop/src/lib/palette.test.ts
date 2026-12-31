import { describe, expect, it } from 'vitest';
import type { CaseSummary } from './api/types';
import { HOSTILE } from './api/hostile';
import {
	NO_LINKS,
	NO_RECORD,
	RECORD_LOADING,
	SCAN_RUNNING,
	commandItems,
	firstActive,
	matchScore,
	moveActive,
	profileMeta,
	rankPalette,
	recordUsernameFromPath,
	usernameItems,
	type PaletteContext
} from './palette';

const summary = (username: string, found = 0, profile: CaseSummary['profile'] = 'none'): CaseSummary => ({
	username,
	last_scanned_at: null,
	sites_checked: 700,
	counts: { found, absent: 0, inconclusive: 0, blocked: 0, rejected: 0 } as CaseSummary['counts'],
	fetched_without_browser: 0,
	profile,
	profile_updated_at: null,
	confident_facts: 0,
	pending_analysis: null,
	person: null
});

const ctx = (over: Partial<PaletteContext> = {}): PaletteContext => ({
	record: null,
	dev: false,
	scanRunning: false,
	connections: true,
	settingsGroups: [
		{ id: 'scanning', label: 'Scanning' },
		{ id: 'ai', label: 'AI model' }
	],
	reasons: { build: 'Needs the engine.', export: 'Export later.' },
	...over
});

const byKey = (items: ReturnType<typeof commandItems>, key: string) => items.find((i) => i.key === key);

describe('commands', () => {
	it('lists record actions disabled with a reason when no record is open, never hides them', () => {
		const items = commandItems(ctx());
		for (const key of ['scan-again', 'export', 'export-txt', 'copy-links', 'delete', 'rebuild', 'found-only']) {
			expect(byKey(items, key)?.disabled).toBe(NO_RECORD);
		}
		expect(byKey(items, 'new-scan')?.disabled).toBeUndefined();
		expect(byKey(items, 'diagnostics')?.disabled).toBeUndefined();
	});

	it('says a loading record is loading', () => {
		expect(byKey(commandItems(ctx({ record: undefined })), 'scan-again')?.disabled).toBe(RECORD_LOADING);
	});

	it('enables what the record allows and names it', () => {
		const items = commandItems(ctx({ record: { username: 'night_owl', links: 3, countsKnown: false } }));
		expect(byKey(items, 'scan-again')?.disabled).toBeUndefined();
		expect(byKey(items, 'scan-again')?.meta).toBe('on night_owl');
		expect(byKey(items, 'export')?.disabled).toBe('Export later.');
		expect(byKey(items, 'export-txt')?.disabled).toBeUndefined();
		expect(byKey(items, 'delete')?.disabled).toBeUndefined();
		expect(byKey(items, 'delete')?.meta).toBe('on night_owl');
		expect(byKey(items, 'copy-links')?.disabled).toBeUndefined();
		expect(byKey(items, 'rebuild')?.disabled).toBe('Needs the engine.');
		expect(byKey(items, 'found-only')?.keys).toEqual(['F']);
		const none = commandItems(ctx({ record: { username: 'x', links: 0, countsKnown: true } }));
		expect(byKey(none, 'copy-links')?.disabled).toBe(NO_LINKS);
		expect(byKey(none, 'export')?.disabled).toBeUndefined();
	});

	it('goes to every screen, each settings group and the three sub-pages', () => {
		const paths = commandItems(ctx())
			.filter((i) => i.command.kind === 'goto')
			.map((i) => (i.command.kind === 'goto' ? i.command.path : ''));
		expect(paths).toEqual([
			'/scan',
			'/library',
			'/people',
			'/connections',
			'/settings',
			'/settings?group=scanning',
			'/settings?group=ai',
			'/settings/browser',
			'/settings/model',
			'/settings/calibration'
		]);
		expect(commandItems(ctx({ connections: false })).some((i) => i.key === 'go-connections')).toBe(false);
	});

	it('offers the recorded scan only in dev builds, disabled while a scan runs', () => {
		expect(commandItems(ctx()).some((i) => i.group === 'developer')).toBe(false);
		expect(byKey(commandItems(ctx({ dev: true })), 'play-recording')?.disabled).toBeUndefined();
		expect(byKey(commandItems(ctx({ dev: true, scanRunning: true })), 'play-recording')?.disabled).toBe(SCAN_RUNNING);
	});

	it('every row that has a key shows it', () => {
		const items = commandItems(ctx());
		expect(byKey(items, 'go-library')?.keys).toEqual(['Ctrl', '2']);
		expect(byKey(items, 'export')?.keys).toEqual(['Ctrl', 'E']);
	});
});

describe('usernames', () => {
	it('describes each case', () => {
		expect(profileMeta(summary('a', 9, 'built'))).toBe('9 found · profile built');
		expect(profileMeta(summary('a', 3))).toBe('3 found · no profile');
		expect(profileMeta(summary('a', 1, 'unreadable'))).toBe('1 found · profile unreadable');
	});

	it('keeps hostile usernames as plain label text and opens their record', () => {
		const [item] = usernameItems([summary(HOSTILE.script)]);
		expect(item?.label).toBe(HOSTILE.script);
		expect(item?.command).toEqual({ kind: 'open-record', username: HOSTILE.script });
	});
});

describe('ranking', () => {
	const items = [
		...usernameItems(['night_owl', 'avery_stone', 'owlbear', 'scanner99', 'q1', 'q2', 'q3'].map((n) => summary(n))),
		...commandItems(ctx({ dev: true }))
	];

	it('an empty query lists every command, the first five usernames, in group order', () => {
		const ranked = rankPalette(items, '  ');
		expect(ranked.sections.map((s) => s.group)).toEqual(['usernames', 'actions', 'goto', 'developer']);
		expect(ranked.sections[0]?.items.length).toBe(5);
		expect(ranked.moreUsernames).toBe(2);
		expect(ranked.flat.length).toBe(items.length - 2);
	});

	it('ranks exact, then prefix, then word start, then substring', () => {
		expect(matchScore('owl', 'owl')).toBeGreaterThan(matchScore('owlbear', 'owl'));
		expect(matchScore('owlbear', 'owl')).toBeGreaterThan(matchScore('night_owl', 'owl'));
		expect(matchScore('night_owl', 'owl')).toBeGreaterThan(matchScore('nightowl', 'owl'));
		expect(matchScore('New scan', 'nscn')).toBeGreaterThan(0);
		expect(matchScore('Library', 'zz')).toBe(0);
		const users = rankPalette(items, 'owl').sections.find((s) => s.group === 'usernames');
		expect(users?.items.map((i) => i.label)).toEqual(['owlbear', 'night_owl']);
	});

	it('matches keywords, case-insensitively, and keeps disabled rows', () => {
		const ranked = rankPalette(items, 'CLIPBOARD');
		expect(ranked.flat.map((i) => i.key)).toContain('copy-links');
		expect(ranked.flat.find((i) => i.key === 'copy-links')?.disabled).toBe(NO_RECORD);
	});

	it('finds nothing for nonsense, and survives a 50,000-character query', () => {
		expect(rankPalette(items, 'qqqqzzzz').flat).toEqual([]);
		expect(rankPalette(items, HOSTILE.long).flat).toEqual([]);
	});

	it('treats markup in a query as text', () => {
		const hostile = usernameItems([summary(HOSTILE.imgOnerror)]);
		expect(rankPalette(hostile, '<img').flat[0]?.label).toBe(HOSTILE.imgOnerror);
	});
});

describe('selection', () => {
	it('arrows wrap, Home/End go to the ends, Page keys stop there', () => {
		expect(moveActive(0, 'ArrowDown', 3)).toBe(1);
		expect(moveActive(2, 'ArrowDown', 3)).toBe(0);
		expect(moveActive(0, 'ArrowUp', 3)).toBe(2);
		expect(moveActive(-1, 'ArrowDown', 3)).toBe(0);
		expect(moveActive(-1, 'ArrowUp', 3)).toBe(2);
		expect(moveActive(1, 'Home', 3)).toBe(0);
		expect(moveActive(1, 'End', 3)).toBe(2);
		expect(moveActive(1, 'PageDown', 30)).toBe(9);
		expect(moveActive(28, 'PageDown', 30)).toBe(29);
		expect(moveActive(3, 'PageUp', 30)).toBe(0);
		expect(moveActive(0, 'ArrowDown', 0)).toBe(-1);
	});

	it('starts on the first enabled row', () => {
		const items = commandItems(ctx()).filter((i) => i.group === 'actions');
		const needsRecord = items.find((i) => i.disabled)!;
		const disabledFirst = [needsRecord, items[0]!];
		expect(firstActive(disabledFirst)).toBe(1);
		expect(firstActive([needsRecord])).toBe(0);
		expect(firstActive([])).toBe(-1);
	});
});

describe('record path', () => {
	it('reads the username of a record route', () => {
		expect(recordUsernameFromPath('/library/night_owl')).toBe('night_owl');
		expect(recordUsernameFromPath(`/library/${encodeURIComponent('a b/<x>')}`)).toBe('a b/<x>');
		expect(recordUsernameFromPath('/library')).toBeNull();
		expect(recordUsernameFromPath('/library/a/b')).toBeNull();
		expect(recordUsernameFromPath('/library/%E0%A4%A')).toBeNull();
	});
});
