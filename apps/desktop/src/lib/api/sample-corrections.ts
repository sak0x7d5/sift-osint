// Corrections for the mock, kept in this page's memory and laid over the
// sample profiles by the engine's own rules (crates/sift-app corrections.rs),
// so the controls do in a plain browser what they do in the app.

import { decidedState, factKey } from '../corrections';
import { codePointCompare } from '../profile';
import type { AccountState, CorrectionsView, ProfileSynthesis, SiteExtraction, Standing } from './types';

type Own = { accounts: Map<string, AccountState>; removed: { field: string; value: string }[] };
type Decision = ProfileSynthesis['source_decisions'][number];
type Values = Map<string, string[]>;

const STANDING: Readonly<Record<AccountState, Standing>> = { theirs: 'confident', unsure: 'unsure', not_them: 'excluded' };
const same = (a: { field: string; value: string }, b: { field: string; value: string }) =>
	a.field === b.field && factKey(a.value) === factKey(b.value);
const strings = (raw: unknown) => (Array.isArray(raw) ? raw : [raw]).filter((v): v is string => typeof v === 'string');

function place(into: Values, field: string, value: string): void {
	const list = into.get(field) ?? [];
	if (!list.includes(value)) into.set(field, [...list, value]);
}

export class SampleCorrections {
	private readonly all = new Map<string, Own>();

	constructor(private readonly extractions: (username: string) => SiteExtraction[]) {}

	reset(): void {
		this.all.clear();
	}

	forget(username: string): void {
		this.all.delete(username);
	}

	private of(username: string): Own {
		const own = this.all.get(username) ?? { accounts: new Map(), removed: [] };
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
		}
	}

	restore(usernames: readonly string[], field: string, value: string): void {
		for (const username of usernames) {
			const own = this.of(username);
			own.removed = own.removed.filter((fact) => !same(fact, { field, value }));
		}
	}

	private automatic(stored: ProfileSynthesis | null, username: string, site: string, person: boolean): Standing | null {
		const decision = stored?.source_decisions.find((d) => d.site_name === site && (!person || d.username === username));
		const state = decision ? decidedState(decision) : null;
		return state === null ? null : STANDING[state];
	}

	/** `stored` is the profile as built. */
	view(usernames: readonly string[], person: boolean, stored: ProfileSynthesis | null): CorrectionsView {
		const view: CorrectionsView = { accounts: [], removed: [] };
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
		return view;
	}

	/** Every value goes where the sites that state it now stand; an account
	 * put back by hand brings the facts its page holds. */
	layOver(usernames: readonly string[], person: boolean, stored: ProfileSynthesis | null): ProfileSynthesis | null {
		const view = this.view(usernames, person, stored);
		if (!stored || view.accounts.length + view.removed.length === 0) return stored;
		const ownerOf = (d: Decision) => (person ? (d.username ?? '') : (usernames[0] ?? ''));
		const said = (username: string, site: string) => this.all.get(username)?.accounts.get(site);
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
		for (const username of usernames) {
			for (const page of this.extractions(username)) {
				const state = said(username, page.site_name);
				const counted = decisions.some(
					(d) => d.site_id === page.site_id && ownerOf(d) === username && ['theirs', 'unsure'].includes(decidedState(d) ?? '')
				);
				if (state === undefined || state === 'not_them' || counted) continue;
				standing.set(page.site_id, STANDING[state]);
				if (!decisions.some((d) => d.site_id === page.site_id)) {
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
						place(extra, field, value);
						const key = `${field}\u0000${value}`;
						const ids = sources.get(key);
						if (!ids) provenance.push({ field, value, source_site_ids: [], origins: ['extraction'] });
						if (!ids?.includes(page.site_id)) sources.set(key, [...(ids ?? []), page.site_id]);
					}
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
				const ids = before.filter((id) => standing.get(id) !== 'excluded');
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
