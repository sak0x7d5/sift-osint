// Dates for people render "1 month ago · 10 Oct": a space on BOTH sides of
// the dot. Svelte drops whitespace at the edges of a tag's content, so a
// separator written in markup as `<span> · {date}</span>` rendered
// "1 month ago· 10 Oct". Every place that builds the string is checked here.

import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import UsernameTable from './library/UsernameTable.svelte';
import RelativeTime from './ui/RelativeTime.svelte';
import KvLine from './ui/KvLine.svelte';
import type { CaseSummary } from '../api/types';
import { peopleDate } from '../format';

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

/** No "x·" or "·x": the dot always has a space on each side. */
function expectSpacedDots(text: string) {
	expect(text).not.toMatch(/\S·|·\S/);
}

const iso = '2026-10-10T12:00:00Z';

describe('people dates keep the space before the dot', () => {
	it('in the Library table', () => {
		const row: CaseSummary = {
			username: 'sak',
			last_scanned_at: iso,
			sites_checked: 680,
			counts: { found: 1, absent: 0, inconclusive: 0, blocked: 0, rejected: 0 },
			fetched_without_browser: 0,
			profile: 'built',
			profile_updated_at: null,
			confident_facts: 0,
			pending_analysis: null,
			person: null
		};
		const root = render(UsernameTable, { rows: [row], onOpen: () => undefined });
		const time = root.querySelector('time');
		expect(time?.textContent).toMatch(/ago · \d+ \w{3}/);
		expectSpacedDots(time?.textContent ?? '');
	});

	it('in RelativeTime, and its header form has no dot at all', () => {
		let root = render(RelativeTime, { iso, now: new Date('2026-11-22T12:00:00Z') });
		expect(root.querySelector('time')?.textContent).toBe('1 month ago · 10 Oct');
		unmount(mounted as Record<string, unknown>);
		target.remove();
		root = render(RelativeTime, { iso, withTime: true, now: new Date('2026-11-22T12:00:00Z') });
		expect(root.querySelector('time')?.textContent).toMatch(/^1 month ago 10 Oct, \d\d:\d\d$/);
	});

	it('in a KvLine date and the one-string form', () => {
		const root = render(KvLine, { items: [{ key: 'Scanned', time: iso }] });
		expectSpacedDots(root.textContent ?? '');
		expect(peopleDate(iso, new Date('2026-11-22T12:00:00Z'))).toBe('1 month ago · 10 Oct');
	});
});
