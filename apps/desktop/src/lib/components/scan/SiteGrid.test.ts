// The site grid in jsdom: one focusable role=grid with roving focus through
// aria-activedescendant, arrows and Enter; and hostile site names, categories
// and URLs through the grid (labels, the FOCUSED read-out, the summary) and
// the found feed, which must stay text.

import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import SiteGrid from './SiteGrid.svelte';
import FoundFeed from './FoundFeed.svelte';
import FeedWithTable from './fixtures/FeedWithTable.svelte';
import { buildGrid, type GridCell } from './grid';
import { HOSTILE, HOSTILE_LIST } from '../../api/hostile';
import type { Finding } from '../../run/reducer';
import type { SiteInfo } from '../../api/types';
import type { FeedRow } from './scan';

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
});

const finding = (name: string, kind: Finding['kind'], url: string | null = `https://e.test/${name.length}`): Finding => ({
	id: `${name.length}-${kind}`,
	kind,
	site_name: name,
	url,
	elapsed_ms: 1,
	confidence: null,
	context: null,
	transport: 'http',
	no_browser: true,
	restored: false
});

const site = (name: string, category: string): SiteInfo => ({ name, category, url_main: null, nsfw: false });

function key(el: Element, k: string, init: KeyboardEventInit = {}) {
	el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init }));
	flushSync();
}

describe('SiteGrid keyboard', () => {
	const sites = [site('A', 'social'), site('B', 'social'), site('C', 'social'), site('D', 'coding')];
	const model = buildGrid(sites, [finding('B', 'found'), finding('D', 'absent')], { total: 4, nsfw: false, finished: false });

	it('is ONE tab stop: the grid, not the cells', () => {
		const root = render(SiteGrid, { model, onOpen: () => {} });
		const grid = root.querySelector('[role="grid"]');
		expect(grid?.getAttribute('tabindex')).toBe('0');
		expect(root.querySelectorAll('[role="gridcell"][tabindex]')).toHaveLength(0);
		expect(root.querySelectorAll('[role="row"]')).toHaveLength(2);
		expect(root.querySelectorAll('[role="gridcell"]')).toHaveLength(4);
	});

	it('starts on the first found cell and moves with the arrows (aria-activedescendant)', () => {
		const root = render(SiteGrid, { model, onOpen: () => {} });
		const grid = root.querySelector('[role="grid"]') as HTMLElement;
		const active = () => root.querySelector(`#${CSS.escape(grid.getAttribute('aria-activedescendant') ?? '')}`);
		expect(active()?.getAttribute('aria-label')).toBe('B, found');
		key(grid, 'ArrowRight');
		expect(active()?.getAttribute('aria-label')).toBe('C, waiting');
		key(grid, 'ArrowDown'); // no layout in jsdom: the next group
		expect(active()?.getAttribute('aria-label')).toBe('D, absent');
		key(grid, 'Home', { ctrlKey: true });
		expect(active()?.getAttribute('aria-label')).toBe('A, waiting');
		expect(root.querySelectorAll('.cell.cur')).toHaveLength(1);
		expect(root.querySelector('.gridread')?.textContent).toContain('A');
	});

	it('Enter opens the current site; other keys are left alone', () => {
		const onOpen = vi.fn<(cell: GridCell) => void>();
		const root = render(SiteGrid, { model, onOpen });
		const grid = root.querySelector('[role="grid"]') as HTMLElement;
		key(grid, 'Enter');
		expect(onOpen).toHaveBeenCalledTimes(1);
		expect(onOpen.mock.calls[0]?.[0].name).toBe('B');
		const event = new KeyboardEvent('keydown', { key: 'q', bubbles: true, cancelable: true });
		grid.dispatchEvent(event);
		expect(event.defaultPrevented).toBe(false);
	});

	it('a click picks a cell', () => {
		const root = render(SiteGrid, { model, onOpen: () => {} });
		const grid = root.querySelector('[role="grid"]') as HTMLElement;
		(root.querySelector('[data-i="3"]') as HTMLElement).click();
		flushSync();
		expect(grid.getAttribute('aria-activedescendant')).toMatch(/-1-3$/);
	});
});

function assertInert(root: HTMLElement) {
	expect(root.querySelectorAll('img, script, iframe, object, embed, style, link, b').length).toBe(0);
	for (const el of Array.from(root.querySelectorAll('*'))) {
		for (const attr of Array.from(el.attributes)) {
			expect(attr.name.startsWith('on'), `inline handler ${attr.name}`).toBe(false);
			expect(attr.value.toLowerCase().includes('javascript:') && ['href', 'src', 'action', 'formaction'].includes(attr.name)).toBe(false);
		}
	}
	expect(root.querySelectorAll('[href]').length).toBe(0);
}

describe('hostile strings stay text', () => {
	it('through the grid: cell labels, category headers, the read-out and the summary', () => {
		const sites = HOSTILE_LIST.map((name, i) => site(name, i % 2 === 0 ? HOSTILE.script : HOSTILE.bracketMarkup));
		const findings = HOSTILE_LIST.map((name) => finding(name, 'found', HOSTILE.javascriptUrl));
		const model = buildGrid(sites, findings, { total: sites.length, nsfw: false, finished: true });
		const root = render(SiteGrid, { model, onOpen: () => {} });
		assertInert(root);
		const labels = Array.from(root.querySelectorAll('[role="gridcell"]')).map((c) => c.getAttribute('aria-label'));
		for (const name of HOSTILE_LIST) expect(labels).toContain(`${name}, found`);
		expect(root.textContent).toContain(HOSTILE.script);
		expect(root.textContent).toContain(HOSTILE.bracketMarkup);
		expect(root.querySelector('.gridread')?.textContent).toContain(HOSTILE.imgOnerror);
		expect(root.querySelector('.visually-hidden')?.textContent).toContain(HOSTILE.rtlOverride);
	});

	it('through the found feed and its full table', () => {
		const rows: FeedRow[] = HOSTILE_LIST.map((name, i) => ({ ...finding(name, 'found', HOSTILE.javascriptUrl), id: String(i), when: '+0:01' }));
		const root = render(FoundFeed, {
			title: 'Found so far',
			rows,
			total: rows.length,
			showAll: false,
			onShowAll: () => {},
			onOpen: () => {},
			table: undefined as never
		});
		assertInert(root);
		for (const name of HOSTILE_LIST) expect(root.textContent).toContain(name);
		expect(root.textContent).toContain(HOSTILE.javascriptUrl);
		// A javascript: address is text only: no Open button (the SourceChip rule).
		expect(root.querySelectorAll('button[aria-label^="Open"]')).toHaveLength(0);

		unmount(mounted as Record<string, unknown>);
		target.remove();
		const safe = render(FoundFeed, {
			title: 'Found so far',
			rows: [
				{ ...finding('web', 'found', 'https://e.test/web'), id: 'a', when: '+0:01' },
				{ ...finding('none', 'found', null), id: 'b', when: '+0:02' },
				{ ...finding('file', 'found', 'file:///c/x'), id: 'c', when: '+0:03' }
			],
			total: 3,
			showAll: false,
			onShowAll: () => {},
			onOpen: () => {},
			table: undefined as never
		});
		expect(Array.from(safe.querySelectorAll('button[aria-label^="Open"]')).map((b) => b.getAttribute('aria-label'))).toEqual([
			'Open web'
		]);

		unmount(mounted as Record<string, unknown>);
		target.remove();
		const withTable = render(FeedWithTable, { rows });
		assertInert(withTable);
		expect(withTable.textContent).toContain(HOSTILE.imgOnerror);
	});
});

describe('SiteGrid category labels', () => {
	it('keep their spaces, and the sites still to check carry no hit count', () => {
		// No site list: answered sites under "other", the rest still to check.
		const model = buildGrid(null, [finding('A', 'absent'), finding('B', 'found')], {
			total: 4,
			nsfw: false,
			finished: false
		});
		const root = render(SiteGrid, { model, onOpen: () => {} });
		const heads = Array.from(root.querySelectorAll('.cname')).map((c) => (c.textContent ?? '').replace(/\s+/g, ' ').trim());
		expect(heads.some((h) => /^\S+ \d+ · \d+ hit$/.test(h))).toBe(true);
		for (const h of heads) expect(h).not.toMatch(/\S·|·\S/);
		const waiting = heads.find((h) => h.startsWith('still to check'));
		expect(waiting).toBe('still to check 2');
	});
});
