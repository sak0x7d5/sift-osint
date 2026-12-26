// Every fixture the Rust test (src-tauri/tests/fixtures.rs) wrote, loaded
// through the runtime guards for the TypeScript types. The Rust test proves
// the fixtures are what the commands return; this proves the TypeScript types
// describe them. Together a change on either side that the other does not
// follow fails a test.

import { describe, expect, it } from 'vitest';
import {
	appErrorGuard,
	appStatusGuard,
	arr,
	calibrationRowGuard,
	caseSummaryGuard,
	deleteResultGuard,
	linkSuggestionGuard,
	personSummaryGuard,
	personViewGuard,
	problems,
	recordViewGuard,
	settingsViewGuard,
	sharedFactGuard,
	siteExtractionGuard,
	siteInfoGuard,
	usernameListingGuard,
	type Guard
} from './guards';
import type { CaseSummary, ProfileSynthesis, RecordView, SiteExtraction, UsernameListing } from './types';
import { computeSharedFacts } from './sample-data';
import { FIXTURES, resetMockLibrary, resetMockSettings } from './mock';
import * as client from './client';

function guardFor(name: string): Guard<unknown> {
	if (name === 'app_status.json') return appStatusGuard;
	if (name === 'list_usernames.json') return arr(usernameListingGuard);
	if (name.startsWith('record.') || name.startsWith('record_corrected.')) return recordViewGuard;
	if (name.startsWith('extractions.')) return arr(siteExtractionGuard);
	if (name === 'list_people.json') return arr(personSummaryGuard);
	if (name === 'suggest_links.json') return arr(linkSuggestionGuard);
	if (name.startsWith('person.')) return personViewGuard;
	if (name.startsWith('person_extractions.')) return arr(siteExtractionGuard);
	if (name === 'list_cases.json') return arr(caseSummaryGuard);
	if (name === 'list_sites.json') return arr(siteInfoGuard);
	if (name === 'shared_facts.json') return arr(sharedFactGuard);
	if (name === 'get_settings.json') return settingsViewGuard;
	if (name === 'get_calibrations.json') return arr(calibrationRowGuard);
	if (name.startsWith('delete_username.')) return deleteResultGuard;
	if (name === 'save_settings.json') return settingsViewGuard;
	throw new Error(`${name}: no guard for this fixture; add one`);
}

const names = Object.keys(FIXTURES).sort();

describe('engine fixtures match the TypeScript types', () => {
	it('has the expected set of fixtures', () => {
		expect(names).toContain('app_status.json');
		expect(names).toContain('list_usernames.json');
		for (const name of ['list_cases.json', 'list_sites.json', 'shared_facts.json', 'get_settings.json', 'get_calibrations.json']) {
			expect(names).toContain(name);
		}
		expect(names.filter((n) => n.startsWith('record.')).length).toBeGreaterThanOrEqual(3);
		expect(names.filter((n) => n.startsWith('extractions.')).length).toBeGreaterThanOrEqual(3);
	});

	it.each(names)('%s passes its guard', (name) => {
		expect(problems(guardFor(name), FIXTURES[name])).toEqual([]);
	});

	it('covers every listed username, the unknown user and a non-ASCII user', () => {
		const listing = FIXTURES['list_usernames.json'] as UsernameListing[];
		const records = names.filter((n) => n.startsWith('record.')).map((n) => FIXTURES[n] as RecordView);
		const recorded = records.map((view) => view.record.username);
		for (const entry of listing) expect(recorded).toContain(entry.username);
		expect(records.some((view) => !view.record.known)).toBe(true);
		expect(recorded.some((username) => /[^\x00-\x7f]/.test(username))).toBe(true);
		for (const name of names.filter((n) => n.startsWith('record.'))) {
			expect(names).toContain(name.replace('record.', 'extractions.'));
		}
	});

	it('keeps never-analysed apart from analysed-and-empty', () => {
		const all = names
			.filter((n) => n.startsWith('extractions.'))
			.flatMap((n) => FIXTURES[n] as SiteExtraction[]);
		const never = all.filter((e) => e.facts === null);
		expect(never.length).toBeGreaterThan(0);
		for (const e of never) {
			expect(e.fact_count).toBe(0);
			expect(e.contract).toBe('unknown');
		}
	});

	it('the guards reject drift in either direction', () => {
		const listing = (FIXTURES['list_usernames.json'] as UsernameListing[])[0];
		expect(problems(usernameListingGuard, { ...listing, extra: 1 })).toEqual(['$.extra: not in the TypeScript type']);
		const { has_profile: _dropped, ...missing } = listing!;
		expect(problems(usernameListingGuard, missing)).toEqual(['$.has_profile: missing']);
		expect(problems(usernameListingGuard, { ...listing, total_sites: '8' })).toEqual([
			'$.total_sites: expected number, got string'
		]);
		// A corrupt stored extraction reads as `facts: {}`; null means never analysed.
		expect(problems(siteExtractionGuard, { ...(FIXTURES['extractions.golden_user.json'] as SiteExtraction[])[0], facts: {} })).toEqual([]);
	});
});

describe('the mock serves the fixtures', () => {
	it('answers the Library reads with the engine JSON', async () => {
		expect(await client.listUsernames()).toEqual(FIXTURES['list_usernames.json']);
		expect(await client.getRecord('golden_user')).toEqual(FIXTURES['record.golden_user.json']);
		expect(await client.getExtractions('golden_user')).toEqual(FIXTURES['extractions.golden_user.json']);
		const nobody = await client.getRecord('someone else');
		expect(nobody).toEqual({ record: { username: 'someone else', known: false }, analysis_counts_known: false, person: null, corrections: { accounts: [], removed: [], levels: [] }, facts: [] });
		expect(await client.getExtractions('someone else')).toEqual([]);
		expect(problems(appStatusGuard, await client.appStatus())).toEqual([]);
	});

	it('refuses Export JSON the way the engine does without the contract hash', async () => {
		try {
			await client.exportRecord('golden_user');
			throw new Error('expected a rejection');
		} catch (error) {
			expect(problems(appErrorGuard, error)).toEqual([]);
			expect((error as { code: string }).code).toBe('not_available_yet');
		}
	});

	it('refuses the text export in a plain browser, which has no Save dialog', async () => {
		await expect(client.exportRecord('golden_user', 'txt')).rejects.toMatchObject({ code: 'not_available_yet' });
		await expect(client.exportRecord('nobody here', 'txt')).rejects.toMatchObject({ code: 'not_found' });
	});

	it('deletes a username from the sample library until reset', async () => {
		try {
			const expected = FIXTURES['delete_username.golden_user.json'];
			expect(await client.deleteUsername('golden_user')).toEqual(expected);
			expect((await client.listUsernames()).some((row) => row.username === 'golden_user')).toBe(false);
			expect((await client.listCases()).some((row) => row.username === 'golden_user')).toBe(false);
			expect((await client.getRecord('golden_user')).record.known).toBe(false);
			await expect(client.deleteUsername('golden_user')).rejects.toMatchObject({ code: 'not_found' });
		} finally {
			resetMockLibrary();
		}
		expect((await client.getRecord('golden_user')).record.known).toBe(true);
	});

	it('saves settings and ai_save as merges, answered in the engine shape', async () => {
		try {
			const view = await client.saveSettings({ 'output.density': 'compact', 'scan.concurrency': 10, 'output.theme': 'nord' });
			expect(problems(settingsViewGuard, view)).toEqual([]);
			const fixture = FIXTURES['save_settings.json'] as { values: unknown };
			expect(view.values).toEqual(fixture.values);
			const ai = await client.aiSave({ model: 'qwen3', base_url: 'http://127.0.0.1:8080' });
			expect(ai.values.ai?.model).toBe('qwen3');
			expect(ai.values.output.density).toBe('compact');
		} finally {
			resetMockSettings();
		}
	});
});

const sum = (c: CaseSummary['counts']) => c.found + c.absent + c.inconclusive + c.blocked + c.rejected;

describe('the Field Desk mock', () => {
	it('lists the fixture cases and a dozen more, each with a record that agrees', async () => {
		const cases = await client.listCases();
		expect(problems(arr(caseSummaryGuard), cases)).toEqual([]);
		expect(cases.length).toBeGreaterThanOrEqual(14);
		for (const fixtureCase of FIXTURES['list_cases.json'] as CaseSummary[]) {
			expect(cases).toContainEqual(fixtureCase);
		}
		const states = new Set(cases.map((c) => c.profile));
		expect(states).toEqual(new Set(['built', 'none', 'unreadable']));
		const dates = cases.map((c) => c.last_scanned_at ?? '');
		expect([...dates].sort().reverse()).toEqual(dates);
		for (const c of cases) {
			expect(sum(c.counts)).toBe(c.sites_checked);
			const view = await client.getRecord(c.username);
			expect(problems(recordViewGuard, view)).toEqual([]);
			if (!view.record.known) throw new Error(`${c.username} has no record`);
			expect(view.record.accounts.length).toBe(c.counts.found);
			expect(view.record.unresolved.length).toBe(c.counts.inconclusive + c.counts.blocked + c.counts.rejected);
			expect(view.record.profile_unreadable).toBe(c.profile === 'unreadable');
			expect(view.record.profile !== null).toBe(c.profile === 'built');
			const extractions = await client.getExtractions(c.username);
			expect(problems(arr(siteExtractionGuard), extractions)).toEqual([]);
			expect(extractions.length).toBe(c.counts.found);
		}
	});

	it('serves the real site list, a few hundred sites in many categories', async () => {
		const sites = await client.listSites();
		expect(sites).toEqual(FIXTURES['list_sites.json']);
		expect(sites.length).toBeGreaterThan(300);
		expect(new Set(sites.map((s) => s.category)).size).toBeGreaterThanOrEqual(10);
	});

	it('shares several facts, grouped exactly', async () => {
		const facts = await client.sharedFacts();
		expect(problems(arr(sharedFactGuard), facts)).toEqual([]);
		expect(facts.length).toBeGreaterThanOrEqual(3);
		for (const fact of facts) {
			expect(fact.holders.length).toBeGreaterThanOrEqual(2);
			const holders = fact.holders.map((h) => h.username);
			expect(new Set(holders).size).toBe(holders.length);
		}
		const counts = facts.map((f) => f.holders.length);
		expect([...counts].sort((a, b) => b - a)).toEqual(counts);
		// Case differs: never grouped.
		expect(facts.some((f) => f.value.toLowerCase() === 'porto, portugal' && f.value !== 'Porto, Portugal')).toBe(false);
	});

	it('groups only byte-equal values after trimming', () => {
		const profile = (strong: Record<string, unknown>, unsure: Record<string, unknown> = {}) =>
			({ strong_profile: strong, unsure_profile: unsure }) as unknown as ProfileSynthesis;
		const facts = computeSharedFacts([
			{ username: 'b', profile: profile({ name: 'Alice Smith', email: ['x@y.com'] }) },
			{ username: 'a', profile: profile({ name: ['Alice  Smith'] }, { email: ' x@y.com\n' }) },
			{ username: 'c', profile: profile({ name: ['alice smith'], email: ['X@Y.com', 3] }, { email: ['x@y.com'] }) }
		]);
		expect(facts).toEqual([
			{
				field: 'email',
				value: 'x@y.com',
				holders: [
					{ username: 'a', confidence: 'unsure' },
					{ username: 'b', confidence: 'confident' },
					{ username: 'c', confidence: 'unsure' }
				]
			}
		]);
	});

	it('has a dozen calibrations, some stale', async () => {
		const rows = await client.getCalibrations();
		expect(problems(arr(calibrationRowGuard), rows)).toEqual([]);
		expect(rows.length).toBeGreaterThanOrEqual(12);
		expect(rows.some((r) => r.stale)).toBe(true);
		expect(rows.some((r) => !r.stale)).toBe(true);
		expect(new Set(rows.map((r) => r.tier))).toEqual(new Set(['http', 'browser', 'unverified']));
	});

	it('answers get_settings in the engine shape, density included', async () => {
		const view = await client.getSettings();
		expect(problems(settingsViewGuard, view)).toEqual([]);
		expect(view.values.output.density).toBe('comfortable');
	});
});
