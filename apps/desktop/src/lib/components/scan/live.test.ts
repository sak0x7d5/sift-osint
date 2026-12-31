// What the Scan screen says while a scan runs and after it: the rows by kind
// of site, the sentence above them, and the grouped result lists.

import { describe, expect, it } from 'vitest';
import type { SiteInfo } from '../../api/types';
import { initialRunState, type Check, type Finding, type RunState } from '../../run/reducer';
import {
	isChecking,
	kindRows,
	resultGroups,
	retryable,
	secondsLeft,
	shortUrl,
	silentReason,
	siteTotal,
	sitesDone,
	squareWord,
	statusLine,
	tabRows
} from './live';

const finding = (name: string, kind: Finding['kind'], extra: Partial<Finding> = {}): Finding => ({
	id: name,
	kind,
	site_name: name,
	url: `https://${name}.test/u`,
	elapsed_ms: 10,
	confidence: null,
	context: null,
	transport: 'browser',
	no_browser: false,
	restored: false,
	...extra
});

const check = (name: string, state: Check['state'], extra: Partial<Check> = {}): Check => ({
	site_name: name,
	state,
	since_at: 0,
	limit_ms: 25_000,
	tries: 1,
	again: null,
	kind: null,
	ended_at: null,
	...extra
});

function state(patch: Partial<RunState>, sites: Partial<RunState['sites']> = {}): RunState {
	const s = initialRunState();
	return { ...s, status: 'running', ...patch, sites: { ...s.sites, started_at: 0, ...sites } };
}

const places = (concurrency: number, transport: 'auto' | 'browser' | 'http' = 'browser') =>
	({
		concurrency: { value: concurrency, source: 'default' },
		transport: { value: transport, source: 'default' }
	}) as unknown as RunState['resolved'];

describe('phases', () => {
	it('checking lasts until the sites are done, not until the run is', () => {
		expect(isChecking(state({}))).toBe(true);
		expect(isChecking(state({}, { finished_at: 5 }))).toBe(false);
		expect(isChecking(state({ status: 'finished' }))).toBe(false);
		expect(isChecking(state({ status: 'lost' }))).toBe(false);
		expect(sitesDone(state({}, { nothing_to_check: 680 }))).toBe(true);
	});

	it('takes the size of the site list until the engine says how many it checks', () => {
		expect(siteTotal(state({}, { total: 0, scan_total: null }), 680)).toBe(680);
		expect(siteTotal(state({}, { total: 681, scan_total: 681 }), 680)).toBe(681);
		expect(siteTotal(state({ status: 'finished' }, { total: 12, scan_total: null }), 680)).toBe(12);
	});
});

const site = (name: string, category: string | null, nsfw = false): SiteInfo => ({ name, category, url_main: null, nsfw });

describe('the rows by kind of site', () => {
	const list = [
		site('x', 'misc'),
		site('a', 'gaming'),
		site('b', 'social'),
		site('c', 'social'),
		site('d', 'social'),
		site('adult', 'xx NSFW xx', true)
	];
	const s = state(
		{
			findings: [finding('d', 'found', { restored: true }), finding('c', 'blocked')],
			checks: [
				check('c', 'done', { kind: 'blocked' }),
				check('b', 'running', { since_at: 50 }),
				check('a', 'waiting', { again: 'timeout' })
			]
		},
		{ restored: 1, completed: 2, total: 5, scan_total: 4 }
	);
	const kinds = (rows: ReturnType<typeof kindRows>) => rows.map((r) => [r.name, r.squares.map((q) => q.kind)]);

	it('one square per site: earlier rows, then sites as they started, then the rest', () => {
		// Largest kind first, the unsorted ones last, whatever has been found.
		expect(kinds(kindRows(s, 5, list))).toEqual([
			['Social', ['found', 'blocked', 'running']],
			['Gaming', ['waiting']],
			['Other', ['unchecked']]
		]);
	});

	it('names the accounts, counts the silence, and says what a row waits for the longest', () => {
		const more = { ...s, checks: [...s.checks, check('b2', 'running', { since_at: 9 })] };
		const [social] = kindRows(more, 6, [...list, site('b2', 'social')]);
		expect(social?.accounts.map((f) => f.site_name)).toEqual(['d']);
		expect(social?.silent).toBe(1);
		expect(social?.asking?.site_name).toBe('b2');
		// Only an answered site opens.
		expect(social?.squares.filter((q) => q.url !== null).map((q) => q.name)).toEqual(['d', 'c']);
	});

	it('leaves NSFW sites out of a run that does not cover them, and in one that does', () => {
		expect(kindRows(s, 5, list).some((r) => r.name === 'NSFW')).toBe(false);
		expect(kindRows(s, 6, list).some((r) => r.name === 'NSFW')).toBe(true);
	});

	it('has as many squares as the run has sites, with any list or none', () => {
		const count = (rows: ReturnType<typeof kindRows>) => rows.reduce((n, r) => n + r.squares.length, 0);
		for (const total of [3, 5, 6, 40]) {
			expect(count(kindRows(s, Math.max(total, 4), list))).toBe(Math.max(total, 4));
			expect(kindRows(s, Math.max(total, 4), null).map((r) => [r.name, r.squares.length])).toEqual([['All sites', Math.max(total, 4)]]);
		}
	});

	it('says what every kind of square means, in words', () => {
		const words = ['found', 'absent', 'inconclusive', 'blocked', 'rejected', 'running', 'waiting', 'unchecked'] as const;
		expect(new Set(words.map((k) => squareWord(k))).size).toBe(words.length);
		expect(squareWord('waiting', 'second_look')).not.toBe(squareWord('waiting', 'timeout'));
	});
});

describe('the sentence above them', () => {
	const running = (n: number, extra: Partial<Check> = {}) => Array.from({ length: n }, (_, i) => check(`s${i}`, 'running', extra));

	it('counts the sites being checked, never more than there are places', () => {
		const s = state({ checks: running(31), resolved: places(30) }, { live_completed: 5, completed: 5 });
		expect(statusLine(s, 680)).toBe('Checking 30 sites right now');
		// Auto keeps places for plain requests and for the browser.
		expect(statusLine({ ...s, resolved: places(30, 'auto') }, 680)).toBe('Checking 31 sites right now');
		expect(statusLine({ ...s, sites: { ...s.sites, live_completed: 0 } }, 680)).toBe('Checking the first 30 sites');
	});

	it('says what the scan waits for at the end', () => {
		const s = state({ checks: running(3), resolved: places(30) }, { completed: 0 });
		expect(statusLine(s, 3)).toBe('Waiting for the last 3 sites');
		expect(statusLine(state({ checks: running(3, { tries: 2 }) }), 3)).toBe('Trying the last 3 sites once more');
		expect(statusLine(state({ checks: running(1) }), 1)).toBe('Waiting for the last site');
		expect(statusLine(state({ checks: [check('a', 'done')] }, { completed: 1 }), 1)).toBe('Finishing');
	});

	it('says when it is still setting up', () => {
		expect(statusLine(state({}, { started_at: null }), 680)).toBe('Getting ready');
		expect(statusLine(state({ checks: [check('a', 'waiting')] }), 680)).toBe('Starting the next sites');
		const s = state({}, { started_at: null });
		s.phases = { ...s.phases, browser: { state: 'starting', since_at: 0, landed_at: null } };
		expect(statusLine(s, 680)).toBe('Starting the browser');
	});

	it('knows how long the last sites can take, and says nothing when it cannot know', () => {
		const last = state({ checks: [check('a', 'running', { since_at: 1_000, limit_ms: 60_000 }), check('b', 'running')] });
		expect(secondsLeft(last, 2, 11_000)).toBe(50);
		expect(secondsLeft(last, 2, 70_000)).toBeNull();
		expect(secondsLeft(last, 3, 11_000)).toBeNull(); // one still to start
		expect(secondsLeft(state({ checks: [check('a', 'running'), check('b', 'waiting')] }), 2, 0)).toBeNull();
		expect(secondsLeft(state({}), 0, 0)).toBeNull();
	});
});

describe('the results', () => {
	const rows = [
		finding('a', 'found'),
		finding('b', 'absent'),
		finding('c', 'inconclusive', { context: 'Timeout Error' }),
		finding('d', 'blocked'),
		finding('e', 'rejected')
	];

	it('sorts every row into exactly one tab', () => {
		expect(tabRows(rows, 'found').map((f) => f.site_name)).toEqual(['a']);
		expect(tabRows(rows, 'absent').map((f) => f.site_name)).toEqual(['b']);
		expect(tabRows(rows, 'silent').map((f) => f.site_name)).toEqual(['c', 'd', 'e']);
	});

	it('asks again everything without an answer, except where the name is not allowed', () => {
		expect(retryable(rows)).toEqual(['c', 'd']);
	});

	it('gives the reason a site did not answer, in plain words', () => {
		const why = (context: string | null, kind: Finding['kind'] = 'inconclusive') => silentReason({ kind, context });
		expect(why('Timeout Error')).toBe('Timed out');
		expect(why('DNS Error')).toBe('Could not connect');
		expect(why('Unexpected Error')).toBe('The check failed');
		expect(why(null)).toBe('Page was unclear');
		expect(why(null, 'blocked')).toBe('Blocked by bot protection');
	});

	it('groups by category, largest first, and puts lone ones together with their own category', () => {
		const list = [site('a', 'social'), site('b', 'social'), site('c', 'coding'), site('d', 'adult_nsfw'), site('e', null)];
		const found = ['e', 'd', 'c', 'b', 'a'].map((n) => finding(n, 'found'));
		const groups = resultGroups(found, 'found', list);
		expect(groups.map((g) => [g.name, g.rows.map((r) => r.finding.site_name)])).toEqual([
			['Social', ['a', 'b']],
			['Other categories', ['c', 'd', 'e']]
		]);
		expect(groups[1]?.rows.map((r) => r.note)).toEqual(['Coding', 'NSFW', null]);
		// Without a site list there is nothing to group by.
		expect(resultGroups(found, 'found', null).map((g) => g.name)).toEqual(['All sites']);
	});

	it('groups what gave no answer by its reason, however few', () => {
		expect(resultGroups(tabRows(rows, 'silent'), 'silent', null).map((g) => g.name)).toEqual([
			'Blocked by bot protection',
			'Name not allowed there',
			'Timed out'
		]);
	});

	it('shortens an address to what tells it apart', () => {
		expect(shortUrl('https://www.github.com/avery/')).toBe('github.com/avery');
		expect(shortUrl('http://x.test/a/b')).toBe('x.test/a/b');
	});
});
