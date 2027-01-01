// A profile while it is being built: folds the AI part of the scan-event
// stream into the pages read so far, and lays their facts out as the profile
// will be. Pure, and the same for a scan and for a build from a record.

import { NO_CORRECTIONS, decidedState, removal, verdictOf, verdicts } from './corrections';
import { pyStrip, sourceName, type ProfileRow } from './profile';
import type { AccountState, CorrectionsView, ScanEvent, SiteExtraction } from './api/types';

export type LivePage = {
	site_id: number;
	site_name: string;
	/** The username it was found under; only while a person's profile is built. */
	username?: string;
	/** `known`: nothing to do, an earlier run read it. `left`: it could not be
	 * read now and stays waiting. */
	state: 'waiting' | 'reading' | 'read' | 'known' | 'left';
	/** What was read; null until then, and for a `known` page. */
	facts: Record<string, string[]> | null;
	fact_count: number;
	/** Whose it is, once judged against the anchors. */
	verdict: AccountState | null;
};

/** `none`: the run is over and had no profile to build. */
export type LiveStage = 'reading' | 'judging' | 'ready' | 'failed' | 'stopped' | 'none';

export type LiveBuild = {
	/** With anchors every account is judged; without, all facts are merged. */
	anchored: boolean;
	person: boolean;
	model_starting: boolean;
	stage: LiveStage;
	pages: readonly LivePage[];
	/** No more pages will be added. */
	closed: boolean;
	/** The pages read in this run, for the time left. */
	timed: number;
	timed_ms: number;
};

export const emptyLive = (): LiveBuild => ({
	anchored: false,
	person: false,
	model_starting: false,
	stage: 'reading',
	pages: [],
	closed: false,
	timed: 0,
	timed_ms: 0
});

type PageEvent = { site_id: number; site_name: string | null; username?: string };

function withPage(live: LiveBuild, e: PageEvent, patch: Partial<LivePage>): LiveBuild {
	const at = live.pages.findIndex((page) => page.site_id === e.site_id);
	const now: LivePage = live.pages[at] ?? {
		site_id: e.site_id,
		site_name: `site ${e.site_id}`,
		state: 'known',
		facts: null,
		fact_count: 0,
		verdict: null
	};
	const next: LivePage = {
		...now,
		...(e.site_name === null ? {} : { site_name: e.site_name }),
		...(live.person && e.username !== undefined ? { username: e.username } : {}),
		...patch
	};
	return { ...live, pages: at === -1 ? [...live.pages, next] : live.pages.with(at, next) };
}

export function liveStep(live: LiveBuild, e: ScanEvent): LiveBuild {
	switch (e.type) {
		case 'run_started':
			return { ...emptyLive(), anchored: e.anchors.length > 0, person: e.person !== undefined };
		case 'ai_model':
			return { ...live, model_starting: e.state === 'starting' || e.state === 'server_failed' };
		case 'ai_job_scheduled':
			return withPage(live, e, { state: 'waiting' });
		case 'ai_job_started':
			return { ...withPage(live, e, { state: 'reading' }), model_starting: false };
		case 'ai_job_finished': {
			if (e.outcome === 'skipped') return withPage(live, e, { state: 'known' });
			const read = withPage(live, e, { state: 'read', facts: e.facts ?? null, fact_count: e.fact_count });
			return { ...read, timed: live.timed + 1, timed_ms: live.timed_ms + e.elapsed_ms };
		}
		case 'ai_job_failed':
		case 'ai_job_deferred':
			return withPage(live, e, { state: 'left' });
		case 'ai_scheduling_closed':
			return { ...live, closed: true };
		case 'synthesis_started':
			return { ...live, stage: 'judging' };
		case 'synthesis_decision':
			return withPage(live, e, { verdict: decidedState({ disposition: '', identity_status: e.identity_status }) });
		case 'synthesis_finished': {
			// An unchanged profile sends no decision of its own: they are in it.
			let done = live;
			if (e.profile.mode === 'anchored') {
				for (const decision of e.profile.source_decisions) done = withPage(done, decision, { verdict: decidedState(decision) });
			}
			return { ...done, stage: 'ready' };
		}
		case 'synthesis_failed':
			return { ...live, stage: 'failed' };
		case 'run_finished': {
			const pages = live.pages.map((page): LivePage => (page.state === 'reading' ? { ...page, state: 'waiting' } : page));
			const ended = ({ completed: 'none', interrupted: 'stopped', failed: 'failed' } as const)[e.outcome];
			return { ...live, pages, closed: true, stage: live.stage === 'ready' || live.stage === 'failed' ? live.stage : ended };
		}
		default:
			return live;
	}
}

export type LiveCounts = { total: number; read: number; withFacts: number; noFacts: number; left: number; toRead: number };

export function liveCounts(live: LiveBuild): LiveCounts {
	const pages = live.pages.filter((page) => page.state !== 'known');
	const read = pages.filter((page) => page.state === 'read');
	const withFacts = read.filter((page) => page.fact_count > 0).length;
	const left = pages.filter((page) => page.state === 'left').length;
	const toRead = pages.length - read.length - left;
	return { total: pages.length, read: read.length, withFacts, noFacts: read.length - withFacts, left, toRead };
}

/** Pages to read before the time left is worth saying. */
const TIMED_ENOUGH = 3;

/** Roughly how long the pages still take: they are read one after another,
 * so it is the average page so far times the pages left. Null while more may
 * come, or too few were read to say. */
export function timeLeft(live: LiveBuild): string | null {
	const { toRead } = liveCounts(live);
	if (live.stage !== 'reading' || !live.closed || live.timed < TIMED_ENOUGH || toRead === 0) return null;
	const seconds = ((live.timed_ms / live.timed) * toRead) / 1000;
	if (seconds < 50) return 'under a minute left';
	const minutes = Math.round(seconds / 60);
	if (minutes < 60) return `about ${minutes} min left`;
	const hours = Math.floor(minutes / 60);
	return `about ${hours} h ${minutes % 60} min left`;
}

// ------------------------------------------------------- the profile so far

/** Fields that would only repeat the name the page was found by. */
const NAME_FIELDS: ReadonlySet<string> = new Set(['full_name', 'aliases', 'usernames', 'name']);
const bare = (text: string) => pyStrip(text).replace(/^@+/, '').replaceAll(' ', '').toLowerCase();

export type LiveSection = {
	/** `open`: found, and not matched to the anchors yet. */
	id: 'confident' | 'unsure' | 'open';
	rows: ProfileRow[];
	values: number;
};

export type LiveLayout = {
	sections: LiveSection[];
	/** The accounts left out, as sources are named. */
	excluded: string[];
	/** Each source, as a correction names it. */
	accounts: ReadonlyMap<string, { site_name: string; username?: string }>;
};

export type LiveInput = {
	live: LiveBuild;
	/** What earlier runs read; pages this run reads again replace theirs. */
	stored: readonly SiteExtraction[];
	/** The username it is for. Ignored for a person, whose pages say. */
	username: string;
	corrections?: CorrectionsView;
};

/** Every fact read so far where the profile will have it, in the order it
 * arrived, so nothing on screen moves when the next page comes in. */
export function liveLayout({ live, stored, username, corrections = NO_CORRECTIONS }: LiveInput): LiveLayout {
	const mine = verdicts(null, corrections);
	const now = new Map(live.pages.map((page) => [page.site_id, page]));
	const pages: Pick<LivePage, 'site_name' | 'username' | 'facts' | 'verdict'>[] = stored.flatMap((page) => {
		const live = now.get(page.site_id);
		return live && live.state !== 'known' ? [] : [{ ...page, verdict: live?.verdict ?? null }];
	});
	pages.push(...live.pages.filter((page) => page.state === 'read'));

	const accounts = new Map<string, { site_name: string; username?: string }>();
	const excluded: string[] = [];
	type Entry = { value: string; sources: string[]; where: Set<LiveSection['id']> };
	const fields = new Map<string, Map<string, Entry>>();
	for (const page of pages) {
		const facts = Object.entries(page.facts ?? {});
		if (facts.length === 0) continue;
		const name = sourceName(page);
		accounts.set(name, { site_name: page.site_name, username: page.username });
		const said = verdictOf(mine, page);
		const state = said.yours ? said.state : live.anchored ? page.verdict : 'theirs';
		if (state === 'not_them') {
			excluded.push(name);
			continue;
		}
		const where = state === 'unsure' ? 'unsure' : state === 'theirs' && live.anchored ? 'confident' : 'open';
		for (const [field, values] of facts) {
			for (const raw of values) {
				const value = pyStrip(raw);
				if (value === '' || removal(corrections, field, value)) continue;
				if (NAME_FIELDS.has(field) && bare(value) === bare(page.username ?? username)) continue;
				const entries = fields.get(field) ?? new Map<string, Entry>();
				fields.set(field, entries);
				const entry = entries.get(value) ?? { value, sources: [], where: new Set() };
				entries.set(value, entry);
				if (!entry.sources.includes(name)) entry.sources.push(name);
				entry.where.add(where);
			}
		}
	}

	// A fact stands where its best source does.
	const best = (entry: Entry) => (['confident', 'unsure', 'open'] as const).find((id) => entry.where.has(id)) ?? 'open';
	const order: readonly LiveSection['id'][] = live.anchored ? ['confident', 'unsure', 'open'] : ['open', 'unsure'];
	const sections = order.flatMap((id) => {
		const rows = [...fields].flatMap(([field, entries]) => {
			const here = [...entries.values()].filter((entry) => (live.anchored || !entry.where.has('open') ? best(entry) : 'open') === id);
			return here.length > 0 ? [{ field, entries: here.map(({ value, sources }) => ({ value, sources })) }] : [];
		});
		return rows.length > 0 ? [{ id, rows, values: rows.reduce((sum, row) => sum + row.entries.length, 0) }] : [];
	});
	return { sections, excluded, accounts };
}
