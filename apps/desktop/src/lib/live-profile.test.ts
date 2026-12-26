import { describe, expect, it } from 'vitest';
import basicText from './run/fixtures/scan-basic.jsonl?raw';
import { emptyLive, liveCounts, liveLayout, liveStep, timeLeft, type LiveBuild } from './live-profile';
import type { CorrectionsView, ScanEvent, SiteExtraction } from './api/types';

const at = (patch: object): ScanEvent => ({ seq: 1, job_id: 'j', at: 0, ...patch }) as unknown as ScanEvent;
const start = (patch: object = {}) => at({ type: 'run_started', kind: 'profile', username: 'avery', anchors: [], ...patch });
const run = (events: ScanEvent[], from: LiveBuild = emptyLive()) => events.reduce(liveStep, from);

const page = (site_id: number, facts: Record<string, string[]>, elapsed_ms = 1000, username = 'avery'): ScanEvent[] => [
	at({ type: 'ai_job_started', site_id, site_name: `Site ${site_id}`, username }),
	at({
		type: 'ai_job_finished',
		site_id,
		site_name: `Site ${site_id}`,
		username,
		outcome: Object.keys(facts).length > 0 ? 'with_facts' : 'no_facts',
		fact_count: Object.values(facts).flat().length,
		facts,
		elapsed_ms,
		model: 'm'
	})
];
const scheduled = (...ids: number[]) => ids.map((site_id) => at({ type: 'ai_job_scheduled', site_id, site_name: `Site ${site_id}` }));
const judged = (site_id: number, identity_status: string) =>
	at({ type: 'synthesis_decision', site_id, site_name: `Site ${site_id}`, identity_status });
const stored = (site_id: number, facts: Record<string, string[]>, username?: string): SiteExtraction =>
	({ site_id, site_name: `Site ${site_id}`, username, facts, fact_count: Object.values(facts).flat().length }) as unknown as SiteExtraction;

const layout = (live: LiveBuild, corrections?: CorrectionsView, before: SiteExtraction[] = []) =>
	liveLayout({ live, stored: before, username: 'avery', corrections });
const shown = (live: LiveBuild, corrections?: CorrectionsView, before: SiteExtraction[] = []) =>
	layout(live, corrections, before).sections.map(({ id, rows }) => [
		id,
		rows.flatMap(({ field, entries }) => entries.map(({ value, sources }) => `${field}=${value} (${sources.join(', ')})`))
	]);

describe('reading the pages', () => {
	it('a page has its facts the moment it was read, while the next is still being read', () => {
		const live = run([start(), ...scheduled(1, 2), ...page(1, { bio: ['Baker'] }), page(2, {})[0]!]);
		expect(live.pages.map((p) => p.state)).toEqual(['read', 'reading']);
		expect(shown(live)).toEqual([['open', ['bio=Baker (Site 1)']]]);
	});

	it('keeps every fact in the order it came, so nothing on screen moves', () => {
		const one = run([start(), ...page(1, { bio: ['Baker'], location: ['Porto'] })]);
		const two = run(page(2, { alias: ['Ave'], bio: ['Potter', 'Baker'] }), one);
		expect(shown(two)).toEqual([
			['open', ['bio=Baker (Site 1, Site 2)', 'bio=Potter (Site 2)', 'location=Porto (Site 1)', 'alias=Ave (Site 2)']]
		]);
	});

	it('counts pages by how they ended, and leaves out those an earlier run had read', () => {
		const live = run([
			start(),
			...scheduled(1, 2, 3, 4, 5),
			...page(1, { bio: ['Baker'] }),
			...page(2, {}),
			at({ type: 'ai_job_finished', site_id: 3, site_name: 'Site 3', outcome: 'skipped', fact_count: 0, elapsed_ms: 0, model: null }),
			at({ type: 'ai_job_failed', site_id: 4, site_name: 'Site 4', error: { code: 'x', message: 'x' } })
		]);
		expect(liveCounts(live)).toEqual({ total: 4, read: 2, withFacts: 1, noFacts: 1, left: 1, toRead: 1 });
	});

	it('starts from what was read before; a page read again replaces its old facts', () => {
		const before = [stored(1, { bio: ['Old'] }), stored(2, { bio: ['Kept'] })];
		const waiting = run([start(), ...scheduled(1)]);
		expect(shown(waiting, undefined, before)).toEqual([['open', ['bio=Kept (Site 2)']]]);
		expect(shown(run(page(1, { bio: ['New'] }), waiting), undefined, before)).toEqual([['open', ['bio=Kept (Site 2)', 'bio=New (Site 1)']]]);
	});

	it('leaves out a name that only repeats the username', () => {
		const live = run([start(), ...page(1, { usernames: ['@Avery', 'ave_s'], bio: ['avery'] })]);
		expect(shown(live)).toEqual([['open', ['usernames=ave_s (Site 1)', 'bio=avery (Site 1)']]]);
	});

	it('names whose page it was while a person is built', () => {
		const live = run([start({ person: 'Avery S' }), ...page(1, { bio: ['Baker'] }, 1, 'ave_s')]);
		expect(shown(live)).toEqual([['open', ['bio=Baker (Site 1 · ave_s)']]]);
	});
});

describe('time left', () => {
	const closed = at({ type: 'ai_scheduling_closed', scheduled_total: 9 });

	it('is said only once no page can be added and three were read', () => {
		const two = [start(), ...scheduled(1, 2, 3, 4, 5, 6), closed, ...page(1, {}, 40_000), ...page(2, {}, 40_000)];
		expect(timeLeft(run(two))).toBeNull();
		expect(timeLeft(run([...two, ...page(3, {}, 40_000)]))).toBe('about 2 min left');
		expect(timeLeft(run([...two, ...page(3, {}, 40_000)].filter((e) => e !== closed)))).toBeNull();
	});

	it('ends with the last page', () => {
		const events = [start(), ...scheduled(1, 2, 3, 4), closed, ...page(1, {}), ...page(2, {}), ...page(3, {})];
		expect(timeLeft(run(events))).toBe('under a minute left');
		expect(timeLeft(run([...events, ...page(4, {})]))).toBeNull();
	});
});

describe('matching to the anchors', () => {
	const anchored = run([
		start({ anchors: ['location:Porto'] }),
		...page(1, { bio: ['Baker'], location: ['Porto'] }),
		...page(2, { bio: ['Baker', 'Drummer'] }),
		...page(3, { bio: ['Pilot'] }),
		at({ type: 'synthesis_started' })
	]);

	it('a fact waits, then goes where its account was put', () => {
		expect(shown(anchored).map(([id]) => id)).toEqual(['open']);
		const some = run([judged(1, 'strong_match'), judged(3, 'reject')], anchored);
		expect(some.stage).toBe('judging');
		expect(shown(some)).toEqual([
			['confident', ['bio=Baker (Site 1, Site 2)', 'location=Porto (Site 1)']],
			['open', ['bio=Drummer (Site 2)']]
		]);
		expect(layout(some).excluded).toEqual(['Site 3']);
		expect(shown(run([judged(2, 'unsure')], some))[1]).toEqual(['unsure', ['bio=Drummer (Site 2)']]);
	});

	it('the finished profile has the last word, for one that did not have to be judged again', () => {
		const profile = {
			mode: 'anchored',
			source_decisions: [
				{ site_id: 1, site_name: 'Site 1', disposition: 'merged', identity_status: 'strong_match' },
				{ site_id: 2, site_name: 'Site 2', disposition: 'excluded', identity_status: 'reject' }
			]
		};
		const done = run([at({ type: 'synthesis_finished', cache_hit: true, profile })], anchored);
		expect(done.stage).toBe('ready');
		expect(layout(done).excluded).toEqual(['Site 2']);
	});
});

describe('corrections during a build', () => {
	const live = run([
		start({ anchors: ['location:Porto'] }),
		...page(1, { bio: ['Baker'] }),
		...page(2, { bio: ['Baker', 'Drummer'] }),
		judged(1, 'reject')
	]);
	const mark = (site: string, state: 'theirs' | 'unsure' | 'not_them'): CorrectionsView => ({
		accounts: [{ site_name: site, state, automatic: null }],
		removed: [],
		levels: []
	});

	it('the user’s decision counts before, and over, the automatic one', () => {
		expect(shown(live, mark('Site 1', 'theirs'))).toEqual([
			['confident', ['bio=Baker (Site 1, Site 2)']],
			['open', ['bio=Drummer (Site 2)']]
		]);
		expect(shown(live, mark('Site 2', 'not_them'))).toEqual([]);
		expect(layout(live, mark('Site 2', 'not_them')).excluded).toEqual(['Site 1', 'Site 2']);
	});

	it('without anchors, an account marked Unsure leaves the rest', () => {
		const merged = run([start(), ...page(1, { bio: ['Baker'] }), ...page(2, { bio: ['Baker', 'Drummer'] })]);
		expect(shown(merged, mark('Site 2', 'unsure'))).toEqual([
			['open', ['bio=Baker (Site 1, Site 2)']],
			['unsure', ['bio=Drummer (Site 2)']]
		]);
	});

	it('a removed fact stays away, however another page spells it', () => {
		const removed: CorrectionsView = { accounts: [], removed: [{ field: 'bio', value: 'baker' }], levels: [] };
		const more = run(page(3, { bio: ['  BAKER '] }), live);
		expect(shown(more, removed)).toEqual([['open', ['bio=Drummer (Site 2)']]]);
	});
});

describe('how it ends', () => {
	it('a stopped build keeps what was read', () => {
		const stopped = at({ type: 'run_finished', outcome: 'interrupted', exit_code: 130 });
		const live = run([start(), ...page(1, { bio: ['Baker'] }), page(2, {})[0]!, stopped]);
		expect(live.stage).toBe('stopped');
		expect(live.pages.map((p) => p.state)).toEqual(['read', 'waiting']);
		expect(shown(live)).toEqual([['open', ['bio=Baker (Site 1)']]]);
	});

	it('a run’s end does not hide that the profile is ready, or that it failed', () => {
		const end = at({ type: 'run_finished', outcome: 'completed', exit_code: 0 });
		expect(run([start(), end]).stage).toBe('none');
		expect(run([start(), at({ type: 'synthesis_failed', error: { code: 'x', message: 'x' } }), end]).stage).toBe('failed');
		const live = basicText
			.trim()
			.split('\n')
			.map((line) => JSON.parse(line) as ScanEvent)
			.reduce(liveStep, emptyLive());
		expect(live.stage).toBe('ready');
		expect(liveCounts(live)).toMatchObject({ withFacts: 4, noFacts: 2, left: 2, toRead: 0 });
	});
});
