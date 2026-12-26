import { afterEach, describe, expect, it } from 'vitest';
import { getPerson, getRecord, removeFact, setAccountState, setFactLevel } from './api/client';
import { resetMockLibrary } from './api/mock';
import type { LevelFact, Words } from './api/types';
import { levelCounts, levelRows, reasonText } from './levels';

afterEach(resetMockLibrary);

const words = (place: Words['place'], label: string | null = null): Words => ({ place, label, before: '', said: '', after: '' });
const why = (reason: LevelFact['reason'], ...sources: [string, (Words | null)?][]) =>
	reasonText({ reason, sources: sources.map(([site_name, said = null]) => ({ site_name, words: said })) });

describe('the reason under a fact', () => {
	it('says what the level rests on, in one line', () => {
		expect(why('agree', ['A'], ['B'])).toBe('2 accounts say it: A and B');
		expect(why('agree', ['A'], ['B'], ['C'], ['D'])).toBe('4 accounts say it: A, B and 2 more');
		expect(why('unchecked', ['A'])).toBe('Only A, and nothing shows whose account that is');
		expect(why('unsure', ['A'])).toBe('A may not be their account');
		expect(why('unsure', ['A'], ['B'])).toBe('A and B may not be their accounts');
		expect(why('not_them', ['A'])).toBe('A is not their account');
		expect(why('no_source')).toBe('No source recorded');
	});

	it('names the part of the page that says it', () => {
		expect(why('about', ['A', words('about', 'Open Graph title')])).toBe('In the title on A');
		expect(why('about', ['A', words('about', 'Twitter description')])).toBe('In the description on A');
		expect(why('about', ['A', words('about', 'given_name')])).toBe('In the “given name” on A');
		expect(why('once', ['A', words('text')])).toBe('Only A, somewhere on the page');
		expect(why('once', ['A', words('reworded')])).toBe('Only A, and not in these words');
		// Its page is not stored, so nothing is claimed about it.
		expect(why('once', ['A'])).toBe('Only A says it');
	});
});

describe('the sample profile shows every kind of level', () => {
	const facts = async () => (await getRecord('night_owl')).facts;
	const one = async (value: string) => (await facts()).find((fact) => fact.value === value)!;

	it('and every reason an anchored profile can have', async () => {
		const all = await facts();
		expect(levelCounts(all)).toEqual({ strong: 7, weak: 5, hidden: 2 });
		expect(new Set(all.map((fact) => fact.reason))).toEqual(new Set(['agree', 'about', 'once', 'unsure', 'not_them']));
		expect(levelRows(all, 'hidden').map((row) => row.field)).toEqual(['birthday', 'location']);
	});

	it('the user’s word holds over the accounts, whatever they turn out to be', async () => {
		await setFactLevel(['night_owl'], 'location', 'kraków,  poland', 'strong');
		expect(await one('Kraków, Poland')).toMatchObject({ level: 'strong', automatic: 'hidden', said: 'strong' });
		await setAccountState('night_owl', 'dev.to', 'not_them');
		await setFactLevel(['night_owl'], 'employer', 'Lanternworks', 'weak');
		expect(await one('Lanternworks')).toMatchObject({ level: 'weak', automatic: 'hidden', reason: 'not_them' });
	});

	it('an account the user says is theirs, or not, moves the automatic level', async () => {
		await setAccountState('night_owl', 'JSFiddle', 'theirs');
		expect(await one('Mara Quigley')).toMatchObject({ level: 'strong', reason: 'about' });
		await setAccountState('night_owl', 'VIEWBUG', 'not_them');
		expect(await one('Bird photography')).toMatchObject({ level: 'weak', reason: 'once' });
	});

	it('a level ends a removal, and a removal ends a level', async () => {
		await removeFact(['night_owl'], 'interests', 'Chess');
		await setFactLevel(['night_owl'], 'interests', 'Chess', 'strong');
		expect((await getRecord('night_owl')).corrections).toMatchObject({ removed: [], levels: [{ value: 'Chess', level: 'strong' }] });
		await removeFact(['night_owl'], 'interests', 'Chess');
		expect((await getRecord('night_owl')).corrections).toMatchObject({ removed: [{ value: 'Chess' }], levels: [] });
	});

	it('in a person, usernames that disagree are counted at the lower level', async () => {
		await setFactLevel(['night_owl'], 'employer', 'Lanternworks', 'strong');
		await setFactLevel(['kestrel.dev'], 'employer', 'Lanternworks', 'weak');
		const { corrections, facts } = await getPerson('Mara Quill');
		expect(corrections.levels).toEqual([
			{ field: 'employer', value: 'Lanternworks', level: 'weak', usernames: ['night_owl', 'kestrel.dev'] }
		]);
		expect(facts.find((fact) => fact.value === 'Lanternworks')).toMatchObject({ level: 'weak', automatic: 'strong' });
	});
});
