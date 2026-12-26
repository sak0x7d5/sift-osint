import { describe, expect, it } from 'vitest';
import { groupSuggestions, shownPeople, usernameChoices } from './people';
import { sourceRail, siteRows, type KnownRecord } from './library';
import { profileLayout } from './profile';
import * as client from './api/client';
import { resetMockLibrary } from './api/mock';
import { arr, linkSuggestionGuard, personSummaryGuard, personViewGuard, problems, siteExtractionGuard } from './api/guards';
import type { CaseSummary, LinkSuggestion } from './api/types';

const pair = (first: string, second: string, first_person: string | null, second_person: string | null, text = 'why'): LinkSuggestion => ({
	first,
	second,
	first_person,
	second_person,
	reasons: [{ username: first, site_name: 'Example', text }]
});

describe('suggestions', () => {
	it('turns pairs into what can be said yes to', () => {
		const [create, add, conflict] = groupSuggestions([
			pair('p1', 'q1', 'P', 'Q'),
			pair('a', 'b', null, null),
			pair('c', 'p1', null, 'P')
		]).map(({ key: _key, reasons: _reasons, ...rest }) => rest);
		expect(create).toEqual({ kind: 'create', usernames: ['a', 'b'] });
		expect(add).toEqual({ kind: 'add', person: 'P', username: 'c' });
		// Never something to accept with one click, and always last.
		expect(conflict).toEqual({ kind: 'conflict', people: ['P', 'Q'], usernames: ['p1', 'q1'] });
	});

	it('says the same thing once, with every reason', () => {
		const grouped = groupSuggestions([pair('c', 'p1', null, 'P', 'one'), pair('c', 'p2', null, 'P', 'two'), pair('c', 'p2', null, 'P', 'two')]);
		expect(grouped).toHaveLength(1);
		expect(grouped[0]?.reasons.map((r) => r.text)).toEqual(['one', 'two']);
	});

	it('leaves out what was hidden', () => {
		const pairs = [pair('a', 'b', null, null)];
		const hidden = new Set(groupSuggestions(pairs).map((s) => s.key));
		expect(groupSuggestions(pairs, hidden)).toEqual([]);
	});
});

describe('picking usernames and people', () => {
	const row = (username: string, person: string | null) =>
		({ username, person, counts: { found: 1 }, last_scanned_at: null }) as unknown as CaseSummary;

	it('lists the free ones first and says who has the others', () => {
		const cases = [row('zed', null), row('ann', 'P'), row('Bob', null)];
		expect(usernameChoices(cases).map((c) => [c.username, c.person])).toEqual([
			['Bob', null],
			['zed', null],
			['ann', 'P']
		]);
		expect(usernameChoices(cases, ' BO ').map((c) => c.username)).toEqual(['Bob']);
	});

	it('finds a person by any of their usernames', async () => {
		const people = await client.listPeople();
		expect(shownPeople(people, 'KESTREL').map((p) => p.name)).toEqual(['Mara Quill']);
		expect(shownPeople(people, '')).toEqual(people);
	});
});

describe('a person in the mock behaves as the engine does', () => {
	it('answers in the engine shape', async () => {
		const people = await client.listPeople();
		expect(problems(arr(personSummaryGuard), people)).toEqual([]);
		for (const { name } of people) {
			expect(problems(personViewGuard, await client.getPerson(name))).toEqual([]);
			expect(problems(arr(siteExtractionGuard), await client.getPersonExtractions(name))).toEqual([]);
		}
		expect(problems(arr(linkSuggestionGuard), await client.suggestLinks())).toEqual([]);
	});

	it('links, goes out of date, unlinks, renames and deletes, and keeps every username', async () => {
		try {
			expect((await client.getPerson('Mara Quill')).profile_outdated).toBe(false);
			await client.linkUsernames('Mara Quill', ['m4ria']);
			const view = await client.getPerson('Mara Quill');
			expect(view.usernames.map((u) => u.username)).toEqual(['night_owl', 'kestrel.dev', 'm4ria']);
			expect(view.profile_outdated).toBe(true);
			expect((await client.getRecord('m4ria')).person).toBe('Mara Quill');
			await expect(client.linkUsernames('Harbour contact', ['m4ria'])).rejects.toMatchObject({ code: 'invalid_input' });
			await client.unlinkUsername('Mara Quill', 'm4ria');
			expect((await client.getPerson('Mara Quill')).profile_outdated).toBe(false);
			await expect(client.renamePerson('Mara Quill', 'harbour CONTACT')).rejects.toMatchObject({ code: 'invalid_input' });
			expect(await client.renamePerson('Mara Quill', '  M.   Quill ')).toBe('M. Quill');
			expect(await client.deletePerson('M. Quill')).toEqual(['night_owl', 'kestrel.dev']);
			expect((await client.getRecord('night_owl')).record.known).toBe(true);
			expect((await client.getRecord('night_owl')).person).toBeNull();
		} finally {
			resetMockLibrary();
		}
	});

	it('a deleted username leaves its person', async () => {
		try {
			await client.deleteUsername('night_owl');
			expect((await client.getPerson('Mara Quill')).usernames.map((u) => u.username)).toEqual(['kestrel.dev']);
		} finally {
			resetMockLibrary();
		}
	});
});

describe('two usernames on one site stay apart', () => {
	const record = {
		username: 'P',
		known: true,
		accounts: [
			{ site_name: 'GitHub', url: 'https://example.org/a', confidence: 'Confirmed', transport: 'http', scanned_at: null, username: 'a' },
			{ site_name: 'GitHub', url: 'https://example.org/b', confidence: 'Confirmed', transport: 'browser', scanned_at: null, username: 'b' }
		],
		unresolved: [],
		profile: {
			strong_profile: { full_name: ['Ada Example'] },
			unsure_profile: {},
			mode: 'aggregate',
			anchors: [],
			warnings: [],
			person: 'P',
			provenance: [{ field: 'full_name', value: 'Ada Example', source_site_ids: [1, 2], origins: [] }],
			source_decisions: [
				{ site_id: 1, site_name: 'GitHub', site_url: 'https://example.org/a', disposition: 'aggregated', identity_status: null, username: 'a' },
				{ site_id: 2, site_name: 'GitHub', site_url: 'https://example.org/b', disposition: 'aggregated', identity_status: null, username: 'b' }
			]
		}
	} as unknown as KnownRecord;

	it('in the accounts table', () => {
		const page = (username: string, fact_count: number) => ({ site_name: 'GitHub', username, facts: {}, fact_count }) as never;
		const rows = siteRows(record, [page('b', 3), page('a', 1)], true);
		expect(rows.map((r) => [r.username, r.facts.text])).toEqual([
			['a', '1'],
			['b', '3']
		]);
	});

	it('in the profile and its sources', () => {
		const layout = profileLayout(record.profile!);
		expect(layout.sections[0]?.rows[0]?.entries[0]?.sources).toEqual(['GitHub · a', 'GitHub · b']);
		const rail = sourceRail(
			record.profile!,
			[
				{
					field: 'full_name',
					value: 'Ada Example',
					level: 'strong',
					automatic: 'strong',
					reason: 'agree',
					said: null,
					sources: ['a', 'b'].map((username) => ({ site_name: 'GitHub', username, words: null }))
				}
			],
			record
		);
		expect(rail.map((s) => [s.name, s.url, s.noBrowser])).toEqual([
			['GitHub · a', 'https://example.org/a', true],
			['GitHub · b', 'https://example.org/b', false]
		]);
	});
});
