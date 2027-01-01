// Marks show at once and are saved behind it, in order; one that was not
// saved goes back to what is stored.

import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { AccountState, CorrectionsView } from '../../api/types';

const store = vi.hoisted(() => ({ saved: new Map<string, string>(), fail: false }));
vi.mock('../../api/client', () => ({
	getRecord: async () => ({
		corrections: {
			accounts: [...store.saved].map(([site_name, state]) => ({ site_name, state, automatic: null })),
			removed: []
		} as CorrectionsView
	}),
	setAccountState: async (_name: string, site: string, state: AccountState | null) => {
		await new Promise((done) => setTimeout(done, 1));
		if (store.fail) throw { code: 'database_unavailable', message: 'The database is busy.' };
		if (state === null) store.saved.delete(site);
		else store.saved.set(site, state);
	},
	toAppError: (e: unknown) => e
}));

import { toasts } from '../toasts.svelte';
import { Marks } from './marks.svelte';

beforeEach(() => {
	store.saved = new Map([['Zeta', 'unsure']]);
	store.fail = false;
});
afterEach(() => vi.restoreAllMocks());

it('starts with what was said before, shows a mark at once and saves it for every name', async () => {
	const marks = new Marks();
	await marks.load('avery');
	expect(marks.of(['Zeta'])).toBe('unsure');
	marks.set(['A', 'B'], 'theirs');
	marks.set(['Zeta'], null);
	marks.set(['A', 'B'], 'not_them');
	expect([marks.of(['B']), marks.of(['Zeta'])]).toEqual(['not_them', null]);
	await vi.waitFor(() => expect([...store.saved]).toEqual([['A', 'not_them'], ['B', 'not_them']]));
	expect(marks.of(['A'])).toBe('not_them');
});

it('says so when a mark was not saved, and shows what is stored', async () => {
	const show = vi.spyOn(toasts, 'show').mockReturnValue(1);
	const marks = new Marks();
	await marks.load('avery');
	store.fail = true;
	marks.set(['Zeta'], 'theirs');
	await vi.waitFor(() => expect(marks.of(['Zeta'])).toBe('unsure'));
	expect(show).toHaveBeenCalledExactlyOnceWith('error', 'That was not saved: The database is busy.', undefined);
});

it('a preview keeps its marks on the screen only', async () => {
	const marks = new Marks();
	await marks.load(null);
	marks.set(['A'], 'theirs');
	await new Promise((done) => setTimeout(done, 5));
	expect(marks.of(['A'])).toBe('theirs');
	expect(store.saved.has('A')).toBe(false);
});
