// New accounts must not move a name away from under the pointer (KindRows).
// In a .svelte.test.ts file, because its props change while it is mounted.

import { expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import KindRows from './KindRows.svelte';
import type { KindRow } from './live';
import type { Finding } from '../../run/reducer';

const found = (name: string): Finding => ({
	id: name,
	kind: 'found',
	site_name: name,
	url: `https://${name}.test/u`,
	elapsed_ms: 1,
	confidence: null,
	context: null,
	transport: 'browser',
	no_browser: false,
	restored: false
});
const rows = (...names: string[]): KindRow[] => [{ name: 'Social', squares: [], accounts: names.map(found), silent: 0, open: 0, asking: null }];

it('new accounts wait while the pointer moves over the names, and come once it rests or leaves', () => {
	vi.useFakeTimers();
	const props = $state({ rows: rows('Alpha'), now: 0, onOpen: () => {} });
	const target = document.createElement('div');
	const mounted = mount(KindRows, { target, props });
	flushSync();
	const names = () => Array.from(target.querySelectorAll('.accounts .name')).map((el) => el.textContent);
	const pointer = (type: string) => {
		target.querySelector('.found')!.dispatchEvent(new MouseEvent(type, { bubbles: true }));
		flushSync();
	};
	const find = (...all: string[]) => {
		props.rows = rows(...all);
		flushSync();
	};

	pointer('pointermove');
	find('Alpha', 'Beta');
	expect(names()).toEqual(['Alpha']);
	vi.advanceTimersByTime(2_000);
	flushSync();
	expect(names()).toEqual(['Alpha', 'Beta']);

	pointer('pointermove');
	find('Alpha', 'Beta', 'Gamma');
	expect(names()).toEqual(['Alpha', 'Beta']);
	pointer('pointerleave');
	expect(names()).toEqual(['Alpha', 'Beta', 'Gamma']);

	void unmount(mounted);
	vi.useRealTimers();
});
