// What the Scan screen says while a scan runs and after it: what it waits
// for, the kinds of site, and which site belongs to which result.

import { describe, expect, it } from 'vitest';
import type { SiteInfo } from '../../api/types';
import { initialRunState, type Check, type Finding, type RunState } from '../../run/reducer';
import {
	averageSpeed,
	isChecking,
	resultRows,
	retryable,
	shortUrl,
	silentReason,
	siteTotal,
	sitesDone,
	siteKinds,
	waitingLine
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
	page: null,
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

describe('the kinds of site', () => {
	it('come largest first with the unsorted ones last, whatever the list says first', () => {
		const list = [site('x', 'misc'), site('y', null), site('z', 'misc'), site('a', 'gaming'), site('b', 'social'), site('c', 'social'), site('d', 'xx NSFW xx', true)];
		const { of, order } = siteKinds(list);
		expect(order).toEqual(['Social', 'Gaming', 'NSFW', 'Other']);
		expect([of.get('b'), of.get('x'), of.get('y'), of.get('d')]).toEqual(['Social', 'Other', 'Other', 'NSFW']);
		expect(siteKinds(null).order).toEqual(['Other']);
	});
});

describe('what stands in for the speed', () => {
	const running = (n: number) => Array.from({ length: n }, (_, i) => check(`s${i}`, 'running', { since_at: i }));

	it('nothing while answers come in', () => {
		expect(waitingLine(state({ checks: running(3) }, { live_completed: 5, completed: 5 }), 680)).toBeNull();
	});

	it('what it is setting up, before the first answer', () => {
		expect(waitingLine(state({}, { started_at: null }), 680)).toBe('Getting ready');
		expect(waitingLine(state({}), 680)).toBe('Starting');
		expect(waitingLine(state({ checks: running(3) }), 680)).toBe('Starting');
		const s = state({}, { started_at: null });
		s.phases = { ...s.phases, browser: { state: 'starting', since_at: 0, landed_at: null } };
		expect(waitingLine(s, 680)).toBe('Starting the browser');
	});

	it('the sites it waits for, once every one was started, the longest wait first', () => {
		const done = check('fast', 'done');
		expect(waitingLine(state({ checks: [done, ...running(5).reverse()] }), 6)).toBe('Waiting for s0, s1 and 3 more');
		expect(waitingLine(state({ checks: [done, ...running(1), check('later', 'waiting', { since_at: 9 })] }, { restored: 2 }), 5)).toBe('Waiting for s0 and later');
		expect(waitingLine(state({ checks: [done] }, { completed: 1 }), 1)).toBe('Finishing');
	});
});

it('the average is over this run only, and stops when the sites are done', () => {
	expect(averageSpeed(state({}, { started_at: 2_000, live_completed: 40, restored: 100 }), 12_000)).toBe(4);
	expect(averageSpeed(state({}, { started_at: 2_000, finished_at: 7_000, live_completed: 40 }), 60_000)).toBe(8);
	expect(averageSpeed(state({}, { started_at: null }), 0)).toBe(0);
});

describe('the results', () => {
	const rows = [
		finding('a', 'found'),
		finding('b', 'absent'),
		finding('c', 'inconclusive', { context: 'Timeout Error' }),
		finding('d', 'blocked'),
		finding('e', 'rejected')
	];

	it('gives every row exactly one result', () => {
		expect(resultRows(rows, 'found').map((f) => f.site_name)).toEqual(['a']);
		expect(resultRows(rows, 'absent').map((f) => f.site_name)).toEqual(['b']);
		expect(resultRows(rows, 'silent').map((f) => f.site_name)).toEqual(['c', 'd', 'e']);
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

	it('shortens an address to what tells it apart', () => {
		expect(shortUrl('https://www.github.com/avery/')).toBe('github.com/avery');
		expect(shortUrl('http://x.test/a/b')).toBe('x.test/a/b');
	});
});
