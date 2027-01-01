// The scan in jsdom: the numbers, the accounts, their filters and marks. What
// opens, what is copied and what is asked again; and hostile names, bios and
// addresses, which must stay text everywhere.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import RunCard from './RunCard.svelte';
import AccountList from './AccountList.svelte';
import { HOSTILE, HOSTILE_LIST } from '../../api/hostile';
import { initialRunState, reduceBatch, type Finding, type RunState } from '../../run/reducer';
import { initialTrace, reduceTrace } from '../../run/trace';
import { parseJsonl } from '../../run/player';
import type { AccountState, PageWords, ScanEvent, SiteInfo } from '../../api/types';
import { accountCount } from './accounts';
import { Marks } from './marks.svelte';
import { RECORDINGS } from './recordings';

let mounted: Record<string, unknown> | null = null;
let target: HTMLElement;

beforeAll(() => {
	// jsdom lays nothing out, so there is nowhere to scroll to either.
	Element.prototype.scrollIntoView ??= () => {};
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
const picks = (root: Element) => Array.from(root.querySelectorAll('.pick'));
const names = (root: Element) => Array.from(root.querySelectorAll('li .name')).map(text);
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

const finding = (name: string, kind: Finding['kind'], url: string | null = 'https://e.test/u', page: PageWords | null = null): Finding => ({
	id: `${kind}-${name.slice(0, 40)}-${name.length}`,
	kind,
	site_name: name,
	url,
	elapsed_ms: 1,
	confidence: null,
	context: null,
	transport: 'browser',
	no_browser: false,
	restored: false,
	page
});

const recording = (key: string): ScanEvent[] => parseJsonl(RECORDINGS.find((r) => r.key === key)!.text());

function card(events: readonly ScanEvent[], extra: Record<string, unknown> = {}) {
	const s: RunState = reduceBatch(initialRunState(), events);
	const calls = {
		onMark: vi.fn(),
		onStop: vi.fn(),
		onResume: vi.fn(),
		onRetry: vi.fn(),
		onCopy: vi.fn(),
		onAnother: vi.fn(),
		onOpen: vi.fn(),
		onProfile: vi.fn(),
		onLiveProfile: null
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
		markOf: () => null,
		...calls,
		...extra
	});
	return { root, s, calls };
}

const big = (root: Element) => text(root.querySelector('.big'));
const under = (root: Element) => Array.from(root.querySelectorAll('.under p')).map(text);
const accounts = (n: number) => `${n} ${n === 1 ? 'account' : 'accounts'}`;

describe('the strip', () => {
	const basic = recording('basic');
	const middle = basic.slice(0, basic.findIndex((e) => e.type === 'site_result') + 20);

	it('while checking: the accounts, how far, how long, and the speed with its average', () => {
		const { root, s, calls } = card(middle);
		expect(big(root)).toBe(accounts(accountCount(s.findings)));
		const bar = root.querySelector('[role="progressbar"]')!;
		expect([bar.getAttribute('aria-valuenow'), bar.getAttribute('aria-valuemax')]).toEqual([String(s.sites.completed), String(s.sites.total)]);
		const [far, pace] = under(root);
		expect(far).toMatch(new RegExp(`^${s.sites.completed} of ${s.sites.total} sites · \\d+:\\d\\d$`));
		expect(pace).toMatch(/^[\d.]+ a second · [\d.]+ on average$/);
		// Copying and asking again wait for the end.
		expect(button(root, /^(Copy \d|Check)/)).toBeUndefined();
		click(button(root, /^Stop/));
		expect(calls.onStop).toHaveBeenCalledTimes(1);
	});

	it('Stop is off once pressed', () => {
		expect(button(card(middle, { stopping: true }).root, /^Stopping/)?.disabled).toBe(true);
	});

	it('when done: what it took, every result with its count, and the profile next', () => {
		const { root, s, calls } = card(basic);
		const [took, average] = under(root);
		expect(took).toMatch(new RegExp(`^${s.sites.total} sites in \\d+:\\d\\d$`));
		expect(average).toMatch(/^[\d.]+ a second on average$/);
		const c = s.sites.counts;
		const n = accountCount(s.findings);
		expect(big(root)).toBe(accounts(n));
		expect(picks(root).map(text)).toEqual([
			`Accounts ${n}`,
			`Other pages ${c.found - n}`,
			`No answer ${c.inconclusive + c.blocked + c.rejected}`,
			`Not there ${c.absent}`
		]);
		expect(Array.from(root.querySelectorAll('section button.primary')).map(text)).toEqual(['Build profile']);
		click(button(root, /^Build profile/));
		expect(calls.onProfile).toHaveBeenCalledTimes(1);
	});

	it('a stopped scan says how far it came, and Resume is its main button', () => {
		const { root, s, calls } = card(recording('interrupted'));
		expect(s.sites.total).toBeGreaterThan(s.sites.completed);
		expect(under(root)[0]).toMatch(new RegExp(`^Stopped at \\d+:\\d\\d · ${s.sites.completed} of ${s.sites.total} sites$`));
		expect(Array.from(root.querySelectorAll('section button.primary')).map(text)).toEqual(['Resume']);
		click(button(root, /^Resume/));
		expect(calls.onResume).toHaveBeenCalledTimes(1);
	});

	it('with a profile being built: how far that is, and the way to it past the accounts', () => {
		const onLiveProfile = vi.fn();
		const running = card(basic.slice(0, -1), { onLiveProfile });
		click(button(running.root, /^Profile: \d+ of \d+ pages read$/));
		expect(onLiveProfile).toHaveBeenCalledTimes(1);
		expect(button(card(basic, { onLiveProfile }).root, /^Open profile$/)).toBeDefined();
	});

	it('stopped before any site was checked: no "0 accounts", and nothing to filter', () => {
		const ended = recording('interrupted').at(-1)!;
		const { root } = card([...basic.filter((e) => e.type === 'run_started' || e.type === 'scan_started'), ended]);
		expect(big(root)).toBe('Nothing checked yet');
		expect(root.querySelector('.pick, input, select, li, [role="progressbar"]')).toBeNull();
	});

	it('names the last sites it waits for, and hostile names stay text there', () => {
		const checks = HOSTILE_LIST.slice(0, 2).map((site_name, i) => ({
			site_name,
			state: 'running' as const,
			since_at: i,
			limit_ms: 25_000,
			tries: 1,
			again: null,
			kind: null,
			ended_at: null
		}));
		const { root } = card([], { expected: 2, s: { ...initialRunState(), status: 'running', checks } });
		for (const { site_name } of checks) expect(root.querySelector('.under')?.textContent).toContain(site_name);
		assertInert(root);
	});
});

describe('the accounts', () => {
	const rows = [
		finding('Zeta', 'found', 'https://zeta.test/u'),
		finding('Alpha', 'found', 'https://www.alpha.test/u', { name: 'Avery Stone', about: 'Film photographer' }),
		finding('YouTube User', 'found', 'https://youtube.test/user/u'),
		finding('YouTube Channel', 'found', 'https://youtube.test/c/u', { name: null, about: 'Darkroom videos' }),
		finding('HudsonRock', 'found', 'https://hudson.test/u'),
		finding('Beta', 'absent'),
		finding('Gamma', 'inconclusive'),
		finding('Delta', 'blocked'),
		finding('Epsilon', 'rejected')
	];
	const kind = (name: string, category: string): SiteInfo => ({ name, category, url_main: null, nsfw: false });
	const sites = [kind('Alpha', 'social'), kind('Gamma', 'social'), kind('Beta', 'social'), kind('Zeta', 'coding'), kind('Delta', 'coding'), kind('YouTube User', 'video')];
	const list = (extra: Record<string, unknown> = {}) => {
		const calls = { onOpen: vi.fn(), onCopy: vi.fn(), onRetry: vi.fn(), onMark: vi.fn() };
		return { root: render(AccountList as Component<any>, { findings: rows, sites, checking: false, markOf: () => null, ...calls, ...extra }), ...calls };
	};
	const detail = (root: Element) => root.querySelector('aside');

	it('with words of their own come first, and one account under two names is one', () => {
		const { root } = list();
		expect(Array.from(root.querySelectorAll('.card')).map(text)).toEqual(['Alpha Avery Stone Film photographer', 'YouTube Darkroom videos']);
		expect(Array.from(root.querySelectorAll('.tile')).map(text)).toEqual(['Zeta']);
		expect(picks(root).slice(0, 4).map(text)).toEqual(['Accounts 3', 'Other pages 1', 'No answer 3', 'Not there 1']);
	});

	it('shows the chosen one in full: open it, copy every address it has', () => {
		const { root, onOpen, onCopy } = list();
		expect(text(detail(root)?.querySelector('h2'))).toBe('Alpha');
		click(button(detail(root)!, /^Open page/));
		expect(onOpen).toHaveBeenCalledExactlyOnceWith('https://www.alpha.test/u', 'Alpha');
		click(button(root.querySelector('.list')!, /^YouTube/));
		expect(text(detail(root)?.querySelector('.address'))).toContain('youtube.test/user/u');
		click(button(detail(root)!, /^Copy links/));
		expect(onCopy).toHaveBeenCalledExactlyOnceWith(['https://youtube.test/user/u', 'https://youtube.test/c/u']);
	});

	it('filters by kind and by word, and copies what is shown', () => {
		const { root, onCopy } = list();
		expect(picks(root).slice(4).map(text)).toEqual(['All kinds', 'Social 1', 'Coding 1', 'Video 1']);
		click(button(root, /^Coding/));
		expect(names(root)).toEqual(['Zeta']);
		// The menu of a narrow window is the same choice.
		expect(root.querySelector('select')!.value).toBe('Coding');
		click(button(root, /^Copy 1 link$/));
		expect(onCopy).toHaveBeenCalledExactlyOnceWith(['https://zeta.test/u']);
		click(button(root, /^All kinds/));
		const input = root.querySelector('input')!;
		input.value = 'photog';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(names(root)).toEqual(['Alpha']);
	});

	it('a page that is nobody\'s account says what it is and is not asked about', () => {
		const { root } = list();
		click(button(root, /^Other pages/));
		expect(names(root)).toEqual(['HudsonRock']);
		expect(text(detail(root))).toContain('Stolen data');
		expect(text(detail(root))).not.toContain('Whose account');
	});

	it('gives the reason a site did not answer, and asks again only where that can help', () => {
		const { root, onRetry } = list();
		click(button(root, /^No answer/));
		expect(names(root)).toEqual(['Gamma', 'Delta', 'Epsilon']);
		click(button(root.querySelector('.list')!, /^Delta/));
		expect(text(detail(root))).toContain('Blocked by bot protection');
		click(button(root, /^Check 2 again/));
		expect(onRetry).toHaveBeenCalledExactlyOnceWith(['Gamma', 'Delta']);
	});

	it('nothing found says how many sites gave no answer, and leads to them', () => {
		const { root } = list({ findings: rows.slice(5) });
		expect(text(root.querySelector('.list'))).toBe('No account under this name. 3 sites gave no answer');
		click(button(root, /^3 sites gave no answer/));
		expect(names(root)).toEqual(['Gamma', 'Delta', 'Epsilon']);
	});

	it('without a site list there are no kinds, and no filter for them', () => {
		const { root } = list({ sites: null });
		expect(picks(root)).toHaveLength(4);
		expect(root.querySelector('select')).toBeNull();
	});

	it('hostile names, bios, kinds and addresses stay text, and a javascript: address is never offered', () => {
		const findings = HOSTILE_LIST.map((name) => finding(name, 'found', HOSTILE.javascriptUrl, { name, about: name }));
		const { root } = list({ findings, sites: HOSTILE_LIST.map((name) => kind(name, name)) });
		for (const value of HOSTILE_LIST) expect(root.querySelector('ul')?.textContent).toContain(value);
		assertInert(root);
		expect(button(root, /^(Open page|Copy)/)).toBeUndefined();
	});
});

describe('whose account it is', () => {
	const rows = [finding('YouTube User', 'found'), finding('YouTube Channel', 'found'), finding('Zeta', 'found'), finding('Eta', 'found')];
	const mounted = () => {
		const marks = new Marks();
		const root = render(AccountList as Component<any>, {
			findings: rows,
			sites: null,
			checking: false,
			markOf: (names: readonly string[]) => marks.of(names),
			onMark: (names: readonly string[], state: AccountState | null) => marks.set(names, state),
			onOpen: vi.fn(),
			onCopy: vi.fn(),
			onRetry: null
		});
		return { root, marks };
	};
	const chosen = (root: Element) => text(root.querySelector('aside h2'));
	const state = (root: Element) => text(root.querySelector('[aria-pressed="true"]:not(.pick)'));

	it('marks every name of the account, goes on to the next, and can be taken back', () => {
		const { root, marks } = mounted();
		click(button(root, /^Theirs/));
		expect(marks.corrections.accounts.map((a) => [a.site_name, a.state])).toEqual([
			['YouTube User', 'theirs'],
			['YouTube Channel', 'theirs']
		]);
		expect(chosen(root)).toBe('Zeta');
		expect(text(root.querySelector('.question'))).toBe('Whose account is it? 1 of 3');
		expect(text(root.querySelector('.last'))).toBe('YouTube: Theirs Undo');
		click(button(root, /^Undo/));
		expect(chosen(root)).toBe('YouTube');
		expect(marks.corrections.accounts).toEqual([]);
	});

	it('by keyboard: the letters mark, and changing an answer stays on the account', () => {
		const { root, marks } = mounted();
		const press = (key: string) => {
			root.querySelector('[aria-current="true"]')!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
			flushSync();
		};
		press('n');
		expect(chosen(root)).toBe('Zeta');
		press('ArrowUp');
		expect([chosen(root), state(root)]).toEqual(['YouTube', 'Not them']);
		press('u');
		expect([chosen(root), state(root)]).toEqual(['YouTube', 'Unsure']);
		press('u');
		expect(marks.of(['YouTube User'])).toBeNull();
	});

	it('leaves accounts that are not theirs out of the links to copy', () => {
		const { root } = mounted();
		expect(button(root, /^Copy 3 links$/)).toBeDefined();
		click(button(root, /^Not them/));
		expect(button(root, /^Copy 2 links$/)).toBeDefined();
	});
});
