import { afterEach, describe, expect, it } from 'vitest';
import { getRecord, removeFact, setAccountState, setFactLevel } from './api/client';
import corrected from './api/fixtures/record_corrected.golden_user.json';
import untouched from './api/fixtures/record.golden_user.json';
import { resetMockLibrary } from './api/mock';
import type { CorrectionsView, ProfileSynthesis } from './api/types';
import { NO_CORRECTIONS, correctionCount, decidedState, factKey, removal, verdictOf, verdicts } from './corrections';
import { foundLinks, type KnownRecord } from './library';

afterEach(resetMockLibrary);

describe('the mock lays corrections over a profile as the engine does', () => {
	it('gives the engine’s own answer for the same corrections, and the untouched one once they are undone', async () => {
		const before = await getRecord('golden_user');
		expect(before.facts).toEqual(untouched.facts);
		for (const { site_name, state } of corrected.corrections.accounts) {
			await setAccountState('golden_user', site_name, state as 'theirs' | 'unsure' | 'not_them');
		}
		for (const { field, value } of corrected.corrections.removed) await removeFact(['golden_user'], field, value);
		for (const { field, value, level } of corrected.corrections.levels) {
			await setFactLevel(['golden_user'], field, value, level as 'strong' | 'weak');
		}
		expect(await getRecord('golden_user')).toEqual({ ...corrected, person: null }); // the engine’s sample is linked to one
		resetMockLibrary();
		expect(await getRecord('golden_user')).toEqual(before);
	});
});

describe('whose decision it is', () => {
	const profile = {
		source_decisions: [
			{ site_id: 1, site_name: 'A', disposition: 'merged', identity_status: 'strong_match' },
			{ site_id: 2, site_name: 'B', disposition: 'excluded', identity_status: 'reject' },
			{ site_id: 3, site_name: 'B', username: 'other', disposition: 'aggregated', identity_status: null },
			{ site_id: 4, site_name: 'C', disposition: 'failed', identity_status: null }
		]
	} as unknown as ProfileSynthesis;
	const mine: CorrectionsView = { accounts: [{ site_name: 'B', state: 'theirs', automatic: 'excluded' }], removed: [], levels: [] };

	it('is the user’s over the build’s, and keeps what the build said', () => {
		const all = verdicts(profile, mine);
		expect(verdictOf(all, { site_name: 'A' })).toEqual({ state: 'theirs', yours: false, automatic: 'theirs' });
		expect(verdictOf(all, { site_name: 'B' })).toEqual({ state: 'theirs', yours: true, automatic: 'not_them' });
	});

	it('goes by username too in a person, and is nobody’s where nothing was judged', () => {
		const all = verdicts(profile, NO_CORRECTIONS);
		expect(verdictOf(all, { site_name: 'B' }).state).toBe('not_them');
		expect(verdictOf(all, { site_name: 'B', username: 'other' }).state).toBe('theirs');
		expect(verdictOf(all, { site_name: 'C' }).state).toBeNull();
		expect(verdictOf(all, { site_name: 'new' })).toEqual({ state: null, yours: false, automatic: null });
		expect(decidedState({ disposition: 'merged', identity_status: 'unsure' })).toBe('unsure');
	});
});

describe('removed facts', () => {
	const removed: CorrectionsView = { accounts: [], removed: [{ field: 'bio', value: 'Plays Chess' }], levels: [] };

	it('match other spellings of the same fact, in the same field only', () => {
		expect(removal(removed, 'bio', '  plays \n chess ')).toBeDefined();
		expect(removal(removed, 'interests', 'Plays Chess')).toBeUndefined();
		expect(removal(removed, 'bio', 'Plays chess well')).toBeUndefined();
		expect(correctionCount(removed)).toBe(1);
	});

	it('split words where the engine splits them', () => {
		expect(factKey('a\u0085b\u00a0c')).toBe('a b c');
		expect(factKey('a\ufeffb')).toBe('a\ufeffb');
	});
});

it('the copied links leave out accounts that are not them, and only those', () => {
	const account = (site_name: string, username?: string) => ({ site_name, username, url: `https://${site_name}/${username ?? ''}` });
	const record = { accounts: [account('a'), account('b', 'x'), account('b', 'y')] } as unknown as KnownRecord;
	const wrong: CorrectionsView = {
		accounts: [
			{ site_name: 'a', state: 'unsure', automatic: null },
			{ site_name: 'b', username: 'y', state: 'not_them', automatic: null }
		],
		removed: [],
		levels: []
	};
	expect(foundLinks(record)).toHaveLength(3);
	expect(foundLinks(record, wrong)).toEqual(['https://a/', 'https://b/x']);
});
