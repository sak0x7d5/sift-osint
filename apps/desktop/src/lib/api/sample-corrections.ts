// Corrections for the mock, kept in this page's memory and laid over the
// sample profiles by the engine's own rules (crates/sift-app corrections.rs and
// levels.rs), so the controls do in a plain browser what they do in the app.

import { correctionCount, decidedState, factKey } from '../corrections';
import { codePointCompare } from '../profile';
import type {
	AccountState,
	CorrectionsView,
	FactLevel,
	LevelFact,
	ProfileSynthesis,
	SiteExtraction,
	Standing,
	Words
} from './types';

type Fact = { field: string; value: string };
type Own = { accounts: Map<string, AccountState>; removed: Fact[]; levels: (Fact & { level: FactLevel })[] };
type Decision = ProfileSynthesis['source_decisions'][number];
type Values = Map<string, string[]>;
/** An account as its facts are weighed; `unchecked`: nobody has said whose. */
type Account = AccountState | 'unchecked';
type Weighed = { site: string; owner: string; account: Account };
type OtherPage = { page: SiteExtraction; username: string; state: AccountState };
/** How an account's page says a fact; null when no page is stored. */
export type WordsOf = (username: string, site: string, field: string, value: string) => Words | null;

const STANDING: Readonly<Record<AccountState, Standing>> = { theirs: 'confident', unsure: 'unsure', not_them: 'excluded' };
const LEVEL_STANDING: Readonly<Record<FactLevel, Standing>> = { strong: 'confident', weak: 'unsure' };
const same = (a: Fact, b: Fact) =>
	a.field === b.field && factKey(a.value) === factKey(b.value);
const strings = (raw: unknown) => (Array.isArray(raw) ? raw : [raw]).filter((v): v is string => typeof v === 'string');

function place(into: Values, field: string, value: string): void {
	const list = into.get(field) ?? [];
	if (!list.includes(value)) into.set(field, [...list, value]);
}

/** The level a fact gets by itself, and what that rests on. */
function weigh(sources: readonly (Weighed & { words: Words | null })[]): [LevelFact['automatic'], LevelFact['reason']] {
	if (sources.length === 0) return ['weak', 'no_source'];
	if (sources.every(({ account }) => account === 'not_them')) return ['hidden', 'not_them'];
	const theirs = sources.filter(({ account }) => account === 'theirs');
	if (theirs.length === 0 && !sources.some(({ account }) => account === 'unchecked')) return ['weak', 'unsure'];
	// One site under two usernames is one site.
	if (new Set(sources.map(({ site }) => site)).size > 1) return ['strong', 'agree'];
	if (theirs.length === 0) return ['weak', 'unchecked'];
	return theirs.some(({ words }) => words?.place === 'about') ? ['strong', 'about'] : ['weak', 'once'];
}

export class SampleCorrections {
	private readonly all = new Map<string, Own>();

	constructor(
		private readonly extractions: (username: string) => SiteExtraction[],
		private readonly words: WordsOf
	) {}

	reset(): void {
		this.all.clear();
	}

	forget(username: string): void {
		this.all.delete(username);
	}

	private of(username: string): Own {
		const own = this.all.get(username) ?? { accounts: new Map(), removed: [], levels: [] };
		this.all.set(username, own);
		return own;
	}

	mark(username: string, site: string, state: AccountState | null): void {
		const own = this.of(username);
		if (state === null) own.accounts.delete(site);
		else own.accounts.set(site, state);
	}

	remove(usernames: readonly string[], field: string, value: string): void {
		for (const username of usernames) {
			const own = this.of(username);
			if (!own.removed.some((fact) => same(fact, { field, value }))) own.removed.push({ field, value });
			own.levels = own.levels.filter((fact) => !same(fact, { field, value }));
		}
	}

	restore(usernames: readonly string[], field: string, value: string): void {
		for (const username of usernames) {
			const own = this.of(username);
			own.removed = own.removed.filter((fact) => !same(fact, { field, value }));
		}
	}

	setLevel(usernames: readonly string[], field: string, value: string, level: FactLevel | null): void {
		if (level !== null) this.restore(usernames, field, value);
		for (const username of usernames) {
			const own = this.of(username);
			own.levels = own.levels.filter((fact) => !same(fact, { field, value }));
			if (level !== null) own.levels.push({ field, value, level });
		}
	}

	/** The pages with facts that the build kept out: those the user put into
	 * the profile and, with `leftOut`, those of accounts that are not them. */
	private otherPages(
		usernames: readonly string[],
		person: boolean,
		stored: ProfileSynthesis,
		leftOut: boolean
	): OtherPage[] {
		return usernames.flatMap((username) =>
			this.extractions(username).flatMap((page) => {
				const decision = stored.source_decisions.find(
					(d) => d.site_name === page.site_name && (!person || d.username === username)
				);
				const built = decision ? decidedState(decision) : null;
				const state = this.all.get(username)?.accounts.get(page.site_name) ?? built;
				if (built === 'theirs' || built === 'unsure' || state === null) return [];
				return state !== 'not_them' || leftOut ? [{ page, username, state }] : [];
			})
		);
	}

	/** Every fact with its level, by the engine's rules. */
	facts(usernames: readonly string[], person: boolean, stored: ProfileSynthesis | null): LevelFact[] {
		if (!stored) return [];
		const view = this.view(usernames, person, stored);
		const accounts = new Map<number, Weighed>();
		for (const d of stored.source_decisions) {
			const owner = person ? (d.username ?? '') : (usernames[0] ?? '');
			const said = this.all.get(owner)?.accounts.get(d.site_name);
			const built = decidedState(d);
			const account = said ?? (built === 'theirs' && stored.mode !== 'anchored' ? 'unchecked' : built);
			if (account !== null) accounts.set(d.site_id, { site: d.site_name, owner, account });
		}
		const stated = new Map<string, Fact & { ids: number[] }>();
		const state = (field: string, value: string, ids: readonly number[]) => {
			if (value.trim() === '') return;
			const key = `${field}\u0000${factKey(value)}`;
			const fact = stated.get(key) ?? { field, value: value.trim(), ids: [] };
			stated.set(key, { ...fact, ids: [...new Set([...fact.ids, ...ids])] });
		};
		for (const part of [stored.strong_profile, stored.unsure_profile]) {
			for (const [field, raw] of Object.entries(part)) for (const value of strings(raw)) state(field, value, []);
		}
		for (const item of stored.provenance) state(item.field, item.value, item.source_site_ids);
		for (const { page, username, state: account } of this.otherPages(usernames, person, stored, true)) {
			for (const [field, values] of Object.entries(page.facts ?? {})) for (const value of values) state(field, value, [page.site_id]);
			accounts.set(page.site_id, { site: page.site_name, owner: username, account });
		}

		return [...stated.values()]
			.sort((a, b) => codePointCompare(a.field, b.field))
			.map(({ field, value, ids }) => {
				const named = ids.map((id) => accounts.get(id)).filter((account) => account !== undefined);
				const counted = named.filter(({ account }) => account !== 'not_them');
				const shown = (counted.length > 0 ? counted : named).map((source) => ({
					...source,
					words: source.account === 'not_them' ? null : this.words(source.owner, source.site, field, value)
				}));
				const [automatic, reason] = weigh(shown);
				const said = view.removed.some((fact) => same(fact, { field, value }))
					? 'wrong'
					: (view.levels.find((fact) => same(fact, { field, value }))?.level ?? null);
				return {
					field,
					value,
					level: said === 'wrong' ? 'hidden' : (said ?? automatic),
					automatic,
					reason,
					said,
					sources: shown.map(({ site, owner, words }) => ({ site_name: site, ...(person ? { username: owner } : {}), words }))
				};
			});
	}

	private automatic(stored: ProfileSynthesis | null, username: string, site: string, person: boolean): Standing | null {
		const decision = stored?.source_decisions.find((d) => d.site_name === site && (!person || d.username === username));
		const state = decision ? decidedState(decision) : null;
		return state === null ? null : STANDING[state];
	}

	/** `stored` is the profile as built. */
	view(usernames: readonly string[], person: boolean, stored: ProfileSynthesis | null): CorrectionsView {
		const view: CorrectionsView = { accounts: [], removed: [], levels: [] };
		for (const username of usernames) {
			const own = this.all.get(username);
			for (const [site_name, state] of own?.accounts ?? []) {
				const automatic = this.automatic(stored, username, site_name, person);
				view.accounts.push({ site_name, state, automatic, ...(person ? { username } : {}) });
			}
			for (const fact of own?.removed ?? []) {
				const seen = view.removed.find((other) => same(other, fact));
				if (seen) seen.usernames?.push(username);
				else view.removed.push({ ...fact, ...(person ? { usernames: [username] } : {}) });
			}
		}
		// Two usernames may say different things of one fact: the lower holds.
		for (const username of usernames) {
			for (const fact of this.all.get(username)?.levels ?? []) {
				if (view.removed.some((other) => same(other, fact))) continue;
				const seen = view.levels.find((other) => same(other, fact));
				if (!seen) view.levels.push({ ...fact, ...(person ? { usernames: [username] } : {}) });
				else {
					seen.usernames?.push(username);
					if (fact.level === 'weak') seen.level = 'weak';
				}
			}
		}
		return view;
	}

	/** Every value goes where the sites that state it now stand; an account
	 * put back by hand brings the facts its page holds. */
	layOver(usernames: readonly string[], person: boolean, stored: ProfileSynthesis | null): ProfileSynthesis | null {
		const view = this.view(usernames, person, stored);
		if (!stored || correctionCount(view) === 0) return stored;
		const ownerOf = (d: Decision) => (person ? (d.username ?? '') : (usernames[0] ?? ''));
		const said = (username: string, site: string) => this.all.get(username)?.accounts.get(site);
		const level = (field: string, value: string) => view.levels.find((fact) => same(fact, { field, value }))?.level;
		const gone = (field: string, value: string) => view.removed.some((fact) => same(fact, { field, value }));

		const decisions = [...stored.source_decisions];
		const standing = new Map<number, Standing>();
		const sources = new Map<string, number[]>();
		for (const item of stored.provenance) sources.set(`${item.field}\u0000${item.value}`, [...item.source_site_ids]);
		const provenance = [...stored.provenance];
		const extra: Values = new Map();
		for (const decision of decisions) {
			const state = said(ownerOf(decision), decision.site_name) ?? decidedState(decision);
			if (state !== null) standing.set(decision.site_id, STANDING[state]);
		}
		const others = this.otherPages(usernames, person, stored, view.levels.length > 0);
		// The pages left out come last, as in the engine.
		for (const { page, username, state } of others.toSorted((a, b) => Number(a.state === 'not_them') - Number(b.state === 'not_them'))) {
			standing.set(page.site_id, STANDING[state]);
			if (state !== 'not_them' && !decisions.some((d) => d.site_id === page.site_id)) {
				decisions.push({
					site_id: page.site_id,
					site_name: page.site_name,
					site_url: page.site_url,
					disposition: 'ignored',
					identity_status: null,
					...(person ? { username } : {})
				});
			}
			for (const [field, values] of Object.entries(page.facts ?? {})) {
				for (const value of values) {
					// From a page left out, only what the user wants kept.
					if (state === 'not_them' && level(field, value) === undefined) continue;
					place(extra, field, value);
					const key = `${field}\u0000${value}`;
					const ids = sources.get(key);
					if (!ids) provenance.push({ field, value, source_site_ids: [], origins: ['extraction'] });
					if (!ids?.includes(page.site_id)) sources.set(key, [...(ids ?? []), page.site_id]);
				}
			}
		}

		const rebuilt = (target: Standing, own: Record<string, unknown>, other: Record<string, unknown>) => {
			const into: Values = new Map();
			for (const [from, isOwn] of [
				[Object.entries(own), true],
				[Object.entries(other), false],
				[[...extra], false]
			] as const) {
				for (const [field, raw] of from) {
					for (const value of strings(raw)) {
						if (gone(field, value)) continue;
						const set = level(field, value);
						if (set !== undefined) {
							if (LEVEL_STANDING[set] === target) place(into, field, value);
							continue;
						}
						const ids = sources.get(`${field}\u0000${value}`) ?? [];
						const stays = ids.length > 0 ? ids.some((id) => (standing.has(id) ? standing.get(id) === target : isOwn)) : isOwn;
						if (stays) place(into, field, value);
					}
				}
			}
			return Object.fromEntries([...into].sort(([a], [b]) => codePointCompare(a, b)));
		};
		return {
			...stored,
			strong_profile: rebuilt('confident', stored.strong_profile, stored.unsure_profile),
			unsure_profile: rebuilt('unsure', stored.unsure_profile, stored.strong_profile),
			provenance: provenance.flatMap((item) => {
				const before = sources.get(`${item.field}\u0000${item.value}`) ?? [];
				const kept = before.filter((id) => standing.get(id) !== 'excluded');
				const ids = kept.length === 0 && level(item.field, item.value) !== undefined ? before : kept;
				if (gone(item.field, item.value) || (ids.length === 0 && before.length > 0)) return [];
				return [{ ...item, source_site_ids: ids }];
			}),
			source_decisions: decisions
				.map((decision) => {
					const state = said(ownerOf(decision), decision.site_name);
					if (state === undefined) return decision;
					if (state === 'not_them') return { ...decision, disposition: 'excluded', identity_status: 'reject' };
					if (state === 'theirs' && stored.mode === 'aggregate') return { ...decision, disposition: 'aggregated', identity_status: null };
					return { ...decision, disposition: 'included', identity_status: state === 'theirs' ? 'strong_match' : 'unsure' };
				})
				.sort((a, b) => a.site_id - b.site_id)
		};
	}
}
