// The scan card in jsdom: the strip, the live board, the found accounts and
// the result tabs. What opens, what is copied and what is asked again; what a
// screen reader gets; and hostile site names and addresses, which must stay
// text everywhere.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import RunCard from './RunCard.svelte';
import RunResults from './RunResults.svelte';
import SiteStrip from './SiteStrip.svelte';
import LiveBoard from './LiveBoard.svelte';
import FoundWall from './FoundWall.svelte';
import { HOSTILE, HOSTILE_LIST } from '../../api/hostile';
import { initialRunState, reduceBatch, type Check, type Finding, type RunState } from '../../run/reducer';
import { initialTrace, reduceTrace } from '../../run/trace';
import { parseJsonl } from '../../run/player';
import type { ScanEvent } from '../../api/types';
import { squares } from './live';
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
			// The strip's height is written through the CSSOM; the DOM shows it so.
			if (attr.name === 'style') expect(el.matches('.cells'), `${el.tagName} has a style attribute`).toBe(true);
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
		stopping: false,
		...calls,
		...extra
	});
	return { root, s, calls };
}

describe('the card', () => {
	const basic = recording('basic');
	const middle = basic.slice(0, basic.findIndex((e) => e.type === 'site_result') + 20);

	it('while checking: the count, the speed, the clock, the strip and the names; no result tabs', () => {
		const { root, s, calls } = card(middle);
		expect(text(root.querySelector('.big'))).toBe(`${s.sites.counts.found} found`);
		const bar = root.querySelector('[role="progressbar"]');
		expect(bar?.getAttribute('aria-valuenow')).toBe(String(s.sites.completed));
		expect(bar?.getAttribute('aria-valuemax')).toBe(String(s.sites.total));
		expect(root.querySelectorAll('.strip .cell')).toHaveLength(s.sites.total);
		expect(root.querySelectorAll('.seat')).toHaveLength(s.checks.length);
		expect(text(root)).toContain('sites a second');
		expect(tabs(root)).toHaveLength(0);
		click(button(root, /^Stop/));
		expect(calls.onStop).toHaveBeenCalledTimes(1);
	});

	it('Stop is off once pressed', () => {
		const { root } = card(middle, { stopping: true });
		expect(button(root, /^Stopping/)?.disabled).toBe(true);
	});

	it('when done: the mean speed, the tabs with their counts, and the links to copy', () => {
		const { root, s, calls } = card(basic);
		expect(root.querySelector('[role="progressbar"]')).toBeNull();
		expect(text(root)).toContain('sites a second, on average');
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

describe('the strip', () => {
	const checks = [check('Alpha', 'done', { kind: 'found' }), check('Beta', 'running'), check('Gamma', 'done', { kind: 'found' })];
	const s: RunState = {
		...initialRunState(),
		status: 'running',
		checks,
		findings: [finding('Alpha', 'found', 'https://alpha.test/u'), finding('Gamma', 'found', HOSTILE.javascriptUrl)]
	};
	const props = () => ({ squares: squares(s, 12), checks, done: 2, found: 2, hot: null, onHot: vi.fn(), onOpen: vi.fn() });

	it('names the square pointed at and lights its place on the board', () => {
		const p = props();
		const root = render(SiteStrip, p);
		const cell = root.querySelector('[data-i="1"]')!;
		cell.dispatchEvent(new MouseEvent('pointermove', { bubbles: true }));
		flushSync();
		expect(text(root.querySelector('.tipx'))).toBe('Beta being checked');
		expect(p.onHot).toHaveBeenLastCalledWith(1);
		root.querySelector('.strip')!.dispatchEvent(new MouseEvent('pointerleave'));
		flushSync();
		expect(root.querySelector('.tipx')).toBeNull();
		expect(p.onHot).toHaveBeenLastCalledWith(null);
	});

	it('says the name in full of the site pointed at on the board', () => {
		const root = render(SiteStrip, { ...props(), hot: 2 });
		expect(text(root.querySelector('[data-i="2"].hot .tipx'))).toBe('Gamma found');
	});

	it('opens a site that has answered; never one still running, blank, or with an address that is not http', () => {
		const p = props();
		const root = render(SiteStrip, p);
		for (const i of [1, 2, 7]) click(root.querySelector(`[data-i="${i}"]`));
		expect(p.onOpen).not.toHaveBeenCalled();
		click(root.querySelector('[data-i="0"]'));
		expect(p.onOpen).toHaveBeenCalledExactlyOnceWith('https://alpha.test/u', 'Alpha');
	});
});

describe('the live board', () => {
	it('shows how long a slow site has been out, and leaves the names to the eye', () => {
		const checks = [check('Quick', 'running', { since_at: 9_000 }), check('Slow', 'running', { since_at: 1_000 })];
		const root = render(LiveBoard, {
			checks,
			board: [0, 1, null],
			status: 'Waiting for the last 2 sites',
			left: 16,
			now: 10_000,
			hot: null,
			onHot: () => {}
		});
		expect(Array.from(root.querySelectorAll('.seat')).map(text)).toEqual(['Quick', 'Slow 9s']);
		expect(text(root.querySelector('p'))).toBe('Waiting for the last 2 sites 16 seconds left to answer');
		expect(root.querySelector('.board')?.getAttribute('aria-hidden')).toBe('true');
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
		const root = render(RunResults, { findings: rows, sites: null, onOpen, onRetry: null });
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
		const root = render(RunResults, { findings: rows, sites: null, onOpen: () => {}, onRetry });
		click(tabs(root)[1]);
		click(button(root, /^Check these 2 again/));
		expect(onRetry).toHaveBeenCalledExactlyOnceWith(['Gamma', 'Delta']);
	});

	it('nothing found is not called a firm no while sites gave no answer', () => {
		const root = render(RunResults, { findings: rows.slice(1), sites: null, onOpen: () => {}, onRetry: null });
		expect(text(root)).toContain('No site showed this name. 1 site said it is not there. 2 sites gave no answer, so this is not a firm no.');
		click(button(root, /^See the 2/));
		expect(tabs(root)[1]?.getAttribute('aria-selected')).toBe('true');
	});
});

describe('hostile site names and addresses', () => {
	const found = HOSTILE_LIST.map((name) => finding(name, 'found', HOSTILE.javascriptUrl));

	it('stay text among the found accounts, and a javascript: address opens nothing', () => {
		const onOpen = vi.fn();
		const root = render(FoundWall, { rows: [...found, finding('Safe', 'found')], checks: [], onOpen });
		for (const value of HOSTILE_LIST) expect(root.textContent).toContain(value);
		assertInert(root);
		expect(buttons(root).map((b) => text(b.querySelector('.name')))).toEqual(['Safe']);
	});

	it('stay text in the results', () => {
		const root = render(RunResults, { findings: found, sites: null, onOpen: () => {}, onRetry: null });
		for (const value of HOSTILE_LIST) expect(root.querySelector('[role="tabpanel"]')?.textContent).toContain(value);
		assertInert(root);
		expect(root.querySelectorAll('li button')).toHaveLength(0);
	});

	it('stay text on the strip and on the live board', () => {
		const checks = HOSTILE_LIST.map((name) => check(name, 'running'));
		const s: RunState = { ...initialRunState(), status: 'running', checks };
		const strip = render(SiteStrip, { squares: squares(s, 10), checks, done: 0, found: 0, hot: null, onHot: () => {}, onOpen: () => {} });
		strip.querySelector('[data-i="0"]')!.dispatchEvent(new MouseEvent('pointermove', { bubbles: true }));
		flushSync();
		expect(strip.querySelector('.tipx')?.textContent).toContain(HOSTILE_LIST[0]);
		assertInert(strip);
		unmount(mounted as Record<string, unknown>);
		target.remove();
		const board = render(LiveBoard, { checks, board: checks.map((_, i) => i), status: 'x', left: null, now: 0, hot: null, onHot: () => {} });
		for (const value of HOSTILE_LIST) expect(board.textContent).toContain(value);
		assertInert(board);
	});
});
