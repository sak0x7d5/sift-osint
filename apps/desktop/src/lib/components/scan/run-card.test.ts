// The scan card in jsdom: the rows by kind of site and the result tabs. What opens, what is copied and what is asked again; what a
// screen reader gets; and hostile site names and addresses, which must stay
// text everywhere.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import RunCard from './RunCard.svelte';
import RunResults from './RunResults.svelte';
import KindRows from './KindRows.svelte';
import { HOSTILE, HOSTILE_LIST } from '../../api/hostile';
import { initialRunState, reduceBatch, type Check, type Finding, type RunState } from '../../run/reducer';
import { initialTrace, reduceTrace } from '../../run/trace';
import { parseJsonl } from '../../run/player';
import type { ScanEvent } from '../../api/types';
import { kindRows } from './live';
import { RECORDINGS } from './recordings';

let mounted: Record<string, unknown> | null = null;
let target: HTMLElement;

beforeAll(() => {
	// jsdom lays nothing out, so it has no observer for it either.
	globalThis.ResizeObserver ??= class {
		observe() {}
		unobserve() {}
		disconnect() {}
	};
});

function render<P extends Record<string, any>>(component: Component<P>, props: P) {
	target = document.createElement('div');
	document.body.appendChild(target);
	mounted = mount(component, { target, props }) as Record<string, unknown>;
	flushSync();
	return target;
}

afterEach(() => {
	if (mounted) unmount(mounted);
	mounted = null;
	target?.remove();
});

const text = (el: Element | null | undefined) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const buttons = (root: Element) => Array.from(root.querySelectorAll('button'));
const button = (root: Element, name: RegExp) => buttons(root).find((b) => name.test(text(b)));
const tabs = (root: Element) => Array.from(root.querySelectorAll<HTMLElement>('[role="tab"]'));
const click = (el: Element | null | undefined) => {
	el?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
	flushSync();
};

function assertInert(root: HTMLElement) {
	expect(root.querySelectorAll('img, script, iframe, object, embed, style, link, a').length).toBe(0);
	for (const el of Array.from(root.querySelectorAll('*'))) {
		for (const attr of Array.from(el.attributes)) {
			expect(attr.name.startsWith('on'), `${el.tagName} has ${attr.name}`).toBe(false);
			expect(attr.name, `${el.tagName} has a style attribute`).not.toBe('style');
			expect(['href', 'src', 'action', 'formaction', 'srcdoc'].includes(attr.name)).toBe(false);
		}
	}
}

const finding = (name: string, kind: Finding['kind'], url: string | null = 'https://e.test/u'): Finding => ({
	id: `${kind}-${name.slice(0, 40)}-${name.length}`,
	kind,
	site_name: name,
	url,
	elapsed_ms: 1,
	confidence: null,
	context: null,
	transport: 'browser',
	no_browser: false,
	restored: false
});

const check = (name: string, state: Check['state'], extra: Partial<Check> = {}): Check => ({
	site_name: name,
	state,
	since_at: 0,
	limit_ms: 25_000,
	tries: 1,
	again: null,
	kind: state === 'done' ? 'absent' : null,
	ended_at: null,
	...extra
});

/** The rows a finished run with these findings has. */
const rowsOf = (findings: Finding[]) => kindRows({ ...initialRunState(), findings }, findings.length, null);

const recording = (key: string): ScanEvent[] => parseJsonl(RECORDINGS.find((r) => r.key === key)!.text());

function card(events: readonly ScanEvent[], extra: Record<string, unknown> = {}) {
	const s: RunState = reduceBatch(initialRunState(), events);
	const calls = {
		onStop: vi.fn(),
		onResume: vi.fn(),
		onRetry: vi.fn(),
		onCopy: vi.fn(),
		onRecord: vi.fn(),
		onAnother: vi.fn(),
		onOpen: vi.fn()
	};
	const root = render(RunCard as Component<any>, {
		s,
		trace: reduceTrace(initialTrace(), events),
		now: () => s.last_at,
		sites: null,
		expected: 680,
		preview: false,
		fast: false,
		stopping: false,
		...calls,
		...extra
	});
	return { root, s, calls };
}

describe('the card', () => {
	const basic = recording('basic');
	const middle = basic.slice(0, basic.findIndex((e) => e.type === 'site_result') + 20);

	it('while checking: the count, the speed, the clock and a square per site; no result tabs', () => {
		const { root, s, calls } = card(middle);
		expect(text(root.querySelector('.big'))).toBe(`${s.sites.counts.found} found`);
		const bar = root.querySelector('progress')!;
		expect([bar.value, bar.max]).toEqual([s.sites.completed, s.sites.total]);
		expect(root.querySelectorAll('.squares .sq')).toHaveLength(s.sites.total);
		expect(text(root)).toContain('sites a second');
		expect(tabs(root)).toHaveLength(0);
		click(button(root, /^Stop/));
		expect(calls.onStop).toHaveBeenCalledTimes(1);
	});

	it('Stop is off once pressed', () => {
		const { root } = card(middle, { stopping: true });
		expect(button(root, /^Stopping/)?.disabled).toBe(true);
	});

	it('when done: no speed, the tabs with their counts, and the links to copy', () => {
		const { root, s, calls } = card(basic);
		expect(root.querySelector('progress')).toBeNull();
		expect(text(root)).not.toContain('sites a second');
		const c = s.sites.counts;
		expect(tabs(root).map(text)).toEqual([
			`Found ${c.found}`,
			`No answer ${c.inconclusive + c.blocked + c.rejected}`,
			`Not there ${c.absent}`
		]);
		click(button(root, /^Copy links/));
		const links = s.findings.filter((f) => f.kind === 'found' && f.url).map((f) => f.url);
		expect(calls.onCopy).toHaveBeenCalledWith(links);
		click(button(root, /^Open record/));
		expect(calls.onRecord).toHaveBeenCalledTimes(1);
	});

	it('a stopped scan says what is missing, and Resume is its main button', () => {
		const { root, s, calls } = card(recording('interrupted'));
		const missing = s.sites.total - s.sites.completed;
		expect(missing).toBeGreaterThan(0);
		expect(text(root.querySelector('.note'))).toBe(`Stopped. What was checked is saved; Resume checks the other ${missing}.`);
		expect(text(root)).toContain(`${s.sites.completed} of ${s.sites.total} checked`);
		expect(Array.from(root.querySelectorAll('header button.primary')).map(text)).toEqual(['Resume']);
		click(button(root, /^Resume/));
		expect(calls.onResume).toHaveBeenCalledTimes(1);
	});
});

describe('the rows by kind of site', () => {
	const checks = [
		check('Alpha', 'done', { kind: 'found' }),
		check('Beta', 'running', { since_at: 1_000 }),
		check('Gamma', 'done', { kind: 'found' })
	];
	const s: RunState = {
		...initialRunState(),
		status: 'running',
		checks,
		findings: [finding('Alpha', 'found', 'https://alpha.test/u'), finding('Gamma', 'found', HOSTILE.javascriptUrl)]
	};
	const point = (el: Element, type: string) => {
		el.dispatchEvent(new MouseEvent(type, { bubbles: true }));
		flushSync();
	};

	it('names the square pointed at, and the site waited for with how long it takes', () => {
		const root = render(KindRows, { rows: kindRows(s, 12, null), now: 10_000, onOpen: () => {} });
		point(root.querySelector('[data-i="0:1"]')!, 'pointerover');
		expect(text(root.querySelector('.tipx'))).toBe('Beta being checked');
		root.querySelector('.squares')!.dispatchEvent(new MouseEvent('pointerleave'));
		flushSync();
		expect(root.querySelector('.tipx')).toBeNull();
		expect(text(root.querySelector('.asking'))).toBe('Beta 9s');
		expect(root.querySelector('.asking')?.getAttribute('aria-hidden')).toBe('true');
	});

	it('opens a site that has answered; never one still running, blank, or with an address that is not http', () => {
		const onOpen = vi.fn();
		const root = render(KindRows, { rows: kindRows(s, 12, null), now: 0, onOpen });
		for (const i of [1, 2, 7]) click(root.querySelector(`[data-i="0:${i}"]`));
		expect(onOpen).not.toHaveBeenCalled();
		click(root.querySelector('[data-i="0:0"]'));
		click(button(root, /^Alpha/));
		expect(onOpen.mock.calls).toEqual([
			['https://alpha.test/u', 'Alpha'],
			['https://alpha.test/u', 'Alpha']
		]);
	});

	it('at the end a kind without an account says how much is not known', () => {
		const silent: RunState = { ...s, status: 'finished', findings: [finding('Alpha', 'blocked'), finding('Gamma', 'absent')] };
		const root = render(KindRows, { rows: kindRows(silent, 5, null), now: null, onOpen: () => {} });
		expect(text(root.querySelector('.none'))).toBe('None, but 1 gave no answer and 3 were not checked');
		expect(root.querySelector('.asking')).toBeNull();
		// Nobody is being asked any more.
		expect(root.querySelector('[data-k="running"]')).toBeNull();
	});
});

describe('the results', () => {
	const rows = [
		finding('Alpha', 'found', 'https://www.alpha.test/u'),
		finding('Beta', 'absent'),
		finding('Gamma', 'inconclusive'),
		finding('Delta', 'blocked'),
		finding('Epsilon', 'rejected')
	];

	it('opens an account, and finds a site by name in the open tab', () => {
		const onOpen = vi.fn();
		const root = render(RunResults, { rows: rowsOf(rows), findings: rows, sites: null, onOpen, onRetry: null });
		const account = root.querySelector('li button');
		expect(text(account)).toContain('alpha.test/u');
		click(account);
		expect(onOpen).toHaveBeenCalledExactlyOnceWith('https://www.alpha.test/u', 'Alpha');
		const input = root.querySelector('input')!;
		input.value = 'beta';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(text(root)).toContain('No site here matches “beta”.');
		click(tabs(root)[2]);
		expect(Array.from(root.querySelectorAll('li .name')).map(text)).toEqual(['Beta']);
	});

	it('asks the sites without an answer again, but not where the name is not allowed', () => {
		const onRetry = vi.fn();
		const root = render(RunResults, { rows: rowsOf(rows), findings: rows, sites: null, onOpen: () => {}, onRetry });
		click(tabs(root)[1]);
		click(button(root, /^Check these 2 again/));
		expect(onRetry).toHaveBeenCalledExactlyOnceWith(['Gamma', 'Delta']);
	});

	it('nothing found is not called a firm no while sites gave no answer', () => {
		const root = render(RunResults, { rows: rowsOf(rows.slice(1)), findings: rows.slice(1), sites: null, onOpen: () => {}, onRetry: null });
		expect(text(root)).toContain('No site showed this name. 1 site said it is not there. 2 sites gave no answer, so this is not a firm no.');
		click(button(root, /^See the 2/));
		expect(tabs(root)[1]?.getAttribute('aria-selected')).toBe('true');
	});
});

describe('hostile site names and addresses', () => {
	const found = HOSTILE_LIST.map((name) => finding(name, 'found', HOSTILE.javascriptUrl));

	it('stay text among the found accounts, and a javascript: address opens nothing', () => {
		const onOpen = vi.fn();
		const root = render(KindRows, { rows: rowsOf([...found, finding('Safe', 'found')]), now: 0, onOpen });
		for (const value of HOSTILE_LIST) expect(root.textContent).toContain(value);
		assertInert(root);
		expect(buttons(root).map((b) => text(b.querySelector('.name')))).toEqual(['Safe']);
	});

	it('stay text in the results', () => {
		const root = render(RunResults, { rows: rowsOf(found), findings: found, sites: null, onOpen: () => {}, onRetry: null });
		for (const value of HOSTILE_LIST) expect(root.querySelector('[role="tabpanel"]')?.textContent).toContain(value);
		assertInert(root);
		expect(root.querySelectorAll('li button')).toHaveLength(0);
	});

	it('stay text on a square and as the site waited for', () => {
		const checks = HOSTILE_LIST.map((name) => check(name, 'running'));
		for (const [i, name] of HOSTILE_LIST.entries()) {
			const s: RunState = { ...initialRunState(), status: 'running', checks: checks.slice(i) };
			const root = render(KindRows, { rows: kindRows(s, 10, null), now: 0, onOpen: () => {} });
			root.querySelector('[data-i="0:0"]')!.dispatchEvent(new MouseEvent('pointerover', { bubbles: true }));
			flushSync();
			expect(root.querySelector('.tipx')?.textContent).toContain(name);
			expect(root.querySelector('.asking')?.textContent).toContain(name);
			assertInert(root);
			unmount(mounted as Record<string, unknown>);
			mounted = null;
			target.remove();
		}
	});
});
