// The command palette and Connections in jsdom: hostile strings (usernames,
// fields, values) reach the page only as text, and the palette's keyboard
// contract (combobox + listbox, aria-activedescendant, arrows, Home/End,
// Enter, Esc) holds.

import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount, type Component } from 'svelte';
import { HOSTILE, HOSTILE_LIST } from '../api/hostile';
import type { SharedFact } from '../api/types';
import { commandItems, rankPalette, usernameItems } from '../palette';

const gotoMock = vi.fn(async (..._args: unknown[]) => {});
vi.mock('$app/navigation', () => ({ goto: (...args: unknown[]) => gotoMock(...args) }));
vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/library') } }));

const { default: PaletteResults } = await import('./shell/PaletteResults.svelte');
const { default: CommandPalette } = await import('./shell/CommandPalette.svelte');
const { default: ConnectionsView } = await import('./connections/ConnectionsView.svelte');
const { overlays } = await import('./shell/overlays.svelte.ts');
const { CAUTION, FACT_STEP, HOLDER_CAP, capGroups, filterFacts, groupByField, holderCount, showEntry } = await import(
	'./connections/connections.ts'
);

const URL_ATTRS = ['href', 'src', 'action', 'formaction', 'xlink:href', 'srcdoc', 'data', 'poster'];
let mounted: Record<string, unknown> | null = null;
let target: HTMLElement;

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
	overlays.close();
	gotoMock.mockClear();
});

function assertInert(root: HTMLElement) {
	expect(root.querySelectorAll('img, script, iframe, object, embed, style, link, b').length).toBe(0);
	for (const svg of Array.from(root.querySelectorAll('svg'))) expect(svg.matches('svg.icon')).toBe(true);
	for (const el of Array.from(root.querySelectorAll('*'))) {
		for (const attr of Array.from(el.attributes)) {
			expect(attr.name.startsWith('on'), `${el.tagName} has ${attr.name}`).toBe(false);
			expect(attr.name, `${el.tagName} has a style attribute`).not.toBe('style');
			if (URL_ATTRS.includes(attr.name)) {
				expect(attr.value.trim().toLowerCase().startsWith('javascript:')).toBe(false);
			}
		}
		// No id or aria reference built from data.
		for (const name of ['id', 'aria-labelledby', 'aria-activedescendant', 'aria-controls']) {
			const value = el.getAttribute(name);
			if (value !== null) expect(value).toMatch(/^[a-z0-9 -]+$/);
		}
	}
}

const caseOf = (username: string) => ({
	username,
	last_scanned_at: null,
	sites_checked: 10,
	counts: { found: 2, absent: 0, inconclusive: 0, blocked: 0, rejected: 0 },
	fetched_without_browser: 0,
	profile: 'built' as const,
	profile_updated_at: null,
	confident_facts: 1,
	pending_analysis: null,
	person: null
});

const CTX = {
	record: null,
	dev: true,
	scanRunning: false,
	connections: true,
	settingsGroups: [{ id: 'scanning' as const, label: 'Scanning' }],
	reasons: { build: HOSTILE.bracketMarkup, export: 'later' }
};

describe('palette results', () => {
	const items = [...usernameItems(HOSTILE_LIST.map(caseOf)), ...commandItems(CTX)];

	it('renders hostile usernames and reasons as text, ids from the app only', () => {
		const ranked = rankPalette(items, '');
		const big = rankPalette(usernameItems(HOSTILE_LIST.map(caseOf)), '<');
		const root = render(PaletteResults, {
			sections: [...big.sections, ...ranked.sections.filter((s) => s.group !== 'usernames')],
			active: 0,
			prefix: 'sift-palette-1',
			onPick: () => {},
			onActive: () => {}
		});
		const text = root.textContent ?? '';
		expect(text).toContain(HOSTILE.imgOnerror);
		expect(text).toContain(HOSTILE.script);
		assertInert(root);
		expect(root.querySelector('[role="listbox"]')).not.toBeNull();
		expect(root.querySelectorAll('[role="option"][aria-selected="true"]').length).toBe(1);
	});

	it('lists a disabled command with its reason, aria-disabled, and never runs it', () => {
		const picked: string[] = [];
		const ranked = rankPalette(commandItems({ ...CTX, record: { username: HOSTILE.script, links: 1, countsKnown: true } }), 'rebuild');
		const root = render(PaletteResults, {
			sections: ranked.sections,
			active: 0,
			prefix: 'sift-palette-2',
			onPick: (item) => picked.push(item.key),
			onActive: () => {}
		});
		const option = root.querySelector<HTMLElement>('[role="option"]');
		expect(option?.getAttribute('aria-disabled')).toBe('true');
		expect(option?.textContent).toContain(HOSTILE.bracketMarkup);
		assertInert(root);
	});

	it('shows each row’s key', () => {
		const root = render(PaletteResults, {
			sections: rankPalette(commandItems(CTX), 'library').sections,
			active: 0,
			prefix: 'sift-palette-3',
			onPick: () => {},
			onActive: () => {}
		});
		expect(Array.from(root.querySelectorAll('kbd')).map((k) => k.textContent)).toEqual(['Ctrl', '2']);
	});
});

describe('palette keyboard', () => {
	async function openPalette() {
		const root = render(CommandPalette, {});
		overlays.show('palette');
		flushSync();
		// listCases (mock) resolves on a microtask.
		await new Promise((r) => setTimeout(r, 0));
		flushSync();
		const input = document.querySelector<HTMLInputElement>('input[role="combobox"]');
		expect(input).not.toBeNull();
		return { root, input: input! };
	}
	const key = (el: HTMLElement, k: string) => {
		el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
		flushSync();
	};
	const activeOption = (input: HTMLInputElement) => {
		const id = input.getAttribute('aria-activedescendant');
		return id ? document.getElementById(id) : null;
	};

	it('focuses the input, points aria-activedescendant at the first enabled row, moves with arrows/Home/End', async () => {
		const { input } = await openPalette();
		expect(document.activeElement).toBe(input);
		const first = activeOption(input);
		expect(first?.getAttribute('role')).toBe('option');
		expect(first?.getAttribute('aria-selected')).toBe('true');
		key(input, 'ArrowDown');
		expect(activeOption(input)).not.toBe(first);
		key(input, 'Home');
		const options = Array.from(document.querySelectorAll('[role="option"]'));
		expect(activeOption(input)).toBe(options[0]);
		key(input, 'End');
		expect(activeOption(input)).toBe(options[options.length - 1]);
		key(input, 'ArrowDown');
		expect(activeOption(input)).toBe(options[0]);
	});

	it('filters as you type, says when nothing matches, and Enter runs the active row', async () => {
		const { input } = await openPalette();
		input.value = 'model setup';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(activeOption(input)?.textContent).toContain('Settings · AI model');
		key(input, 'Enter');
		await tick();
		await new Promise((r) => setTimeout(r, 0));
		expect(gotoMock).toHaveBeenCalledWith('/settings?group=ai');
		expect(overlays.open).toBeNull();
	});

	it('Enter on a disabled row does nothing; Esc closes', async () => {
		const { input } = await openPalette();
		input.value = 'rebuild profile';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(activeOption(input)?.getAttribute('aria-disabled')).toBe('true');
		key(input, 'Enter');
		await tick();
		expect(gotoMock).not.toHaveBeenCalled();
		expect(overlays.open).toBe('palette');
		input.value = 'qqqqzzzz';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(document.body.textContent).toContain('Nothing matches “qqqqzzzz”.');
		expect(input.hasAttribute('aria-activedescendant')).toBe(false);
		key(input, 'Escape');
		expect(overlays.open).toBeNull();
	});
});

describe('connections', () => {
	const facts: SharedFact[] = [
		{
			field: 'email',
			value: HOSTILE.imgOnerror,
			holders: [
				{ username: HOSTILE.script, confidence: 'confident' },
				{ username: HOSTILE.rtlOverride, confidence: 'unsure' }
			]
		},
		{
			field: HOSTILE.bracketMarkup,
			value: HOSTILE.javascriptUrl,
			holders: [
				{ username: 'night_owl', confidence: 'confident' },
				{ username: HOSTILE.long, confidence: 'confident' }
			]
		},
		{
			field: 'email',
			value: 'https://example.com/a',
			holders: [
				{ username: 'night_owl', confidence: 'unsure' },
				{ username: 'avery', confidence: 'unsure' }
			]
		}
	];

	it('pure helpers: count, filter, group, entry switch', () => {
		expect(holderCount(facts)).toBe(5);
		expect(filterFacts(facts, 'NIGHT').length).toBe(2);
		expect(filterFacts(facts, 'Email').length).toBe(2);
		expect(filterFacts(facts, '').length).toBe(3);
		expect(groupByField(facts).map((g) => [g.field, g.facts.length])).toEqual([
			['email', 2],
			[HOSTILE.bracketMarkup, 1]
		]);
		expect(showEntry(null)).toBe(false);
		expect(showEntry([])).toBe(false);
		expect(showEntry(facts)).toBe(true);
		expect(showEntry(facts, false)).toBe(false);
	});

	it('renders fields, values and usernames as text; holders open their record; caution always shown', () => {
		const opened: string[] = [];
		const root = render(ConnectionsView, { facts, onOpen: (u: string) => opened.push(u) });
		const text = root.textContent ?? '';
		for (const value of HOSTILE_LIST) expect(text).toContain(value);
		expect(text).toContain(CAUTION);
		assertInert(root);
		// javascript: is shown as text with no Open button; the https value gets one.
		const opens = Array.from(root.querySelectorAll('button')).filter((b) => (b.getAttribute('aria-label') ?? '').startsWith('Open'));
		expect(opens.some((b) => (b.getAttribute('aria-label') ?? '').includes(HOSTILE.javascriptUrl))).toBe(false);
		expect(root.querySelectorAll('.conf.unsure').length).toBe(3);
		const holder = Array.from(root.querySelectorAll<HTMLButtonElement>('button.holder')).find((b) =>
			(b.textContent ?? '').includes(HOSTILE.script)
		);
		holder?.click();
		expect(opened).toEqual([HOSTILE.script]);
	});

	it('loading, empty and error states, each with the caution line', () => {
		let root = render(ConnectionsView, { facts: null, onOpen: () => {} });
		expect(root.querySelector('[aria-busy="true"], .skeleton, [role="status"]')).not.toBeNull();
		expect(root.textContent).toContain(CAUTION);
		unmount(mounted!);
		mounted = null;
		root = render(ConnectionsView, { facts: [], onOpen: () => {} });
		expect(root.textContent).toContain('No value is shared between usernames');
		unmount(mounted!);
		mounted = null;
		const retried: number[] = [];
		root = render(ConnectionsView, {
			facts: null,
			error: { code: 'database_unavailable', message: HOSTILE.script, detail: HOSTILE.imgOnerror },
			onRetry: () => retried.push(1),
			onOpen: () => {}
		});
		expect(root.querySelector('[role="alert"]')).not.toBeNull();
		Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Retry'))?.click();
		expect(retried).toEqual([1]);
		assertInert(root);
	});

	it('a large library draws a capped number of cards and holders; the filter still sees every value', () => {
		const many: SharedFact[] = Array.from({ length: FACT_STEP * 2 + 7 }, (_, i) => ({
			field: i % 2 === 0 ? 'email' : 'name',
			value: `value-${i}`,
			holders: Array.from({ length: HOLDER_CAP + 3 }, (_, h) => ({ username: `user-${i}-${h}`, confidence: 'confident' as const }))
		}));
		expect(capGroups(many, FACT_STEP).hidden).toBe(FACT_STEP + 7);
		const root = render(ConnectionsView, { facts: many, onOpen: () => {} });
		expect(root.querySelectorAll('li.card').length).toBe(FACT_STEP);
		expect(root.querySelectorAll('li.card')[0]!.querySelectorAll('button.holder').length).toBe(HOLDER_CAP);
		// "+3 more" shows the rest of that value's holders.
		const more = Array.from(root.querySelectorAll<HTMLButtonElement>('button.more'))[0]!;
		expect(more.textContent).toContain('+3 more');
		more.click();
		flushSync();
		expect(root.querySelectorAll('li.card')[0]!.querySelectorAll('button.holder').length).toBe(HOLDER_CAP + 3);
		// "Show more" raises the cap in steps.
		const showMore = () => Array.from(root.querySelectorAll('button')).find((b) => (b.textContent ?? '').startsWith('Show'));
		showMore()!.click();
		flushSync();
		expect(root.querySelectorAll('li.card').length).toBe(FACT_STEP * 2);
		showMore()!.click();
		flushSync();
		expect(root.querySelectorAll('li.card').length).toBe(FACT_STEP * 2 + 7);
		expect(showMore()).toBeUndefined();
		// The filter runs over every value, not only the drawn ones.
		const input = root.querySelector<HTMLInputElement>('input[type="search"]')!;
		input.value = `value-${FACT_STEP * 2 + 6}`;
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(root.querySelectorAll('li.card').length).toBe(1);
	});
});
