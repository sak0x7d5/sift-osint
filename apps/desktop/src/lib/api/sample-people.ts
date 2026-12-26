// People for the mock: groups of the mock library's usernames, kept in this
// page's memory, put together by the engine's own rules (crates/sift-app
// people.rs): one person at most per username, a combined record whose
// accounts say which username they were found under, and a profile that goes
// out of date when the usernames change.

import { codePointCompare } from '../profile';
import type {
	AppError,
	CaseSummary,
	LinkSuggestion,
	PersonSummary,
	PersonView,
	ProfileSynthesis,
	RecordView,
	SiteExtraction,
	UsernameRecord
} from './types';

type KnownRecord = Extract<UsernameRecord, { known: true }>;

type Person = { name: string; usernames: string[]; profile: ProfileSynthesis | null; builtAt: string | null };

/** What the people are made of: the mock library's own reads. */
export type PeopleSource = {
	record: (username: string) => RecordView;
	extractions: (username: string) => SiteExtraction[];
	cases: () => CaseSummary[];
};

const refuse = (code: AppError['code'], message: string): AppError => ({ code, message });
const MAX_NAME = 80;

const byName = (a: { site_name: string }, b: { site_name: string }) =>
	codePointCompare(a.site_name.toLowerCase(), b.site_name.toLowerCase());

const latest = (times: (string | null)[]) => times.reduce((a, b) => (a === null || (b !== null && b > a) ? b : a), null);

/** The usernames' profiles merged as an unanchored build merges their pages:
 * a value confident for any of them is confident, sources add up. */
function mergeProfiles(name: string, records: KnownRecord[]): ProfileSynthesis | null {
	const built = records.flatMap((record) => (record.profile ? [{ username: record.username, profile: record.profile }] : []));
	if (built.length === 0) return null;
	const strong = new Map<string, string[]>();
	const unsure = new Map<string, string[]>();
	const provenance = new Map<string, ProfileSynthesis['provenance'][number]>();
	const values = (raw: unknown) => (Array.isArray(raw) ? raw : [raw]).filter((v): v is string => typeof v === 'string');
	const add = (into: Map<string, string[]>, field: string, value: string) => {
		const list = into.get(field) ?? [];
		if (!list.includes(value)) into.set(field, [...list, value]);
	};
	for (const { profile } of built) {
		for (const [field, raw] of Object.entries(profile.strong_profile)) for (const v of values(raw)) add(strong, field, v.trim());
		for (const [field, raw] of Object.entries(profile.unsure_profile)) for (const v of values(raw)) add(unsure, field, v.trim());
		for (const item of profile.provenance) {
			const key = `${item.field}\u0000${item.value.trim()}`;
			const known = provenance.get(key);
			provenance.set(key, {
				field: item.field,
				value: item.value.trim(),
				source_site_ids: [...new Set([...(known?.source_site_ids ?? []), ...item.source_site_ids])],
				origins: item.origins
			});
		}
	}
	for (const [field, list] of unsure) {
		const rest = list.filter((value) => !strong.get(field)?.includes(value));
		if (rest.length > 0) unsure.set(field, rest);
		else unsure.delete(field);
	}
	return {
		schema_version: 8,
		username: name,
		input_hash: `sample-person-${name}`,
		mode: 'aggregate',
		resolution_status: 'aggregated',
		completeness: 'complete',
		strong_profile: Object.fromEntries(strong),
		unsure_profile: Object.fromEntries(unsure),
		provenance: [...provenance.values()],
		source_decisions: built.flatMap(({ username, profile }) =>
			profile.source_decisions.map((decision) => ({ ...decision, username }))
		),
		anchors: [],
		warnings: [],
		person: name,
		usernames: records.map((record) => record.username)
	};
}

export class SamplePeople {
	private people: Person[] = [];

	constructor(
		private readonly source: PeopleSource,
		private readonly seed: { name: string; usernames: string[]; built: boolean }[]
	) {
		this.reset();
	}

	reset(): void {
		this.people = this.seed.map(({ name, usernames, built }) => {
			const records = this.records(usernames);
			const profile = built ? mergeProfiles(name, records) : null;
			return { name, usernames: [...usernames], profile, builtAt: profile ? latest(records.map((r) => r.profile_updated_at)) : null };
		});
	}

	private records(usernames: string[]): KnownRecord[] {
		return usernames.flatMap((username) => {
			const { record } = this.source.record(username);
			return record.known ? [record] : [];
		});
	}

	private find(name: string): Person {
		const person = this.people.find((p) => p.name === name);
		if (!person) throw refuse('not_found', `There is no person called ${name}.`);
		return person;
	}

	personOf(username: string): string | null {
		return this.people.find((p) => p.usernames.includes(username))?.name ?? null;
	}

	/** A deleted username leaves its person. */
	forget(username: string): void {
		for (const person of this.people) person.usernames = person.usernames.filter((name) => name !== username);
	}

	view(name: string): PersonView {
		const person = this.find(name);
		const records = this.records(person.usernames);
		const own = <T>(rows: (record: KnownRecord) => T[]) =>
			records.flatMap((record) => rows(record).map((row) => ({ ...row, username: record.username })));
		const models = new Map<string | null, number>();
		for (const { model, count } of records.flatMap((r) => r.extraction_models)) models.set(model, (models.get(model) ?? 0) + count);
		const sum = (of: (record: KnownRecord) => number) => records.reduce((total, record) => total + of(record), 0);
		return structuredClone({
			name: person.name,
			usernames: person.usernames.map((username) => {
				const record = records.find((r) => r.username === username);
				return {
					username,
					sites_checked: record?.sites_checked ?? 0,
					accounts_found: record?.accounts_found ?? 0,
					last_scanned_at: record?.last_scanned_at ?? null
				};
			}),
			record: {
				username: person.name,
				known: true,
				last_scanned_at: latest(records.map((r) => r.last_scanned_at)),
				sites_checked: sum((r) => r.sites_checked),
				accounts_found: sum((r) => r.accounts_found),
				accounts: own((r) => r.accounts).sort(byName),
				unresolved: own((r) => r.unresolved).sort(byName),
				extraction_models: [...models].map(([model, count]) => ({ model, count })),
				pending_analysis: sum((r) => r.pending_analysis),
				usable_evidence: sum((r) => r.usable_evidence),
				profile_updated_at: person.builtAt,
				profile: person.profile,
				profile_unreadable: false
			},
			profile_outdated:
				person.profile !== null && [...(person.profile.usernames ?? [])].sort().join('\u0000') !== [...person.usernames].sort().join('\u0000'),
			analysis_counts_known: records.every((r) => this.source.record(r.username).analysis_counts_known),
			corrections: { accounts: [], removed: [], levels: [] },
			facts: []
		} satisfies PersonView);
	}

	extractions(name: string): SiteExtraction[] {
		return this.find(name).usernames.flatMap((username) =>
			this.source.extractions(username).map((page) => ({ ...page, username }))
		);
	}

	list(): PersonSummary[] {
		return this.people
			.map((person) => {
				const { record } = this.view(person.name);
				if (!record.known) throw new Error('a person always has a record');
				const strong = Object.values(record.profile?.strong_profile ?? {}).flat();
				return {
					name: person.name,
					usernames: [...person.usernames],
					sites_checked: record.sites_checked,
					accounts_found: record.accounts_found,
					last_scanned_at: record.last_scanned_at,
					profile: record.profile ? ('built' as const) : ('none' as const),
					profile_updated_at: record.profile_updated_at,
					confident_facts: strong.length
				};
			})
			.sort((a, b) => codePointCompare(b.last_scanned_at ?? '', a.last_scanned_at ?? '') || codePointCompare(a.name, b.name));
	}

	private checkName(raw: string, current?: string): string {
		const name = raw.trim().replace(/\s+/g, ' ');
		if (name === '') throw refuse('invalid_input', 'Give this person a name.');
		if ([...name].length > MAX_NAME) throw refuse('invalid_input', `A name can be at most ${MAX_NAME} characters.`);
		const taken = this.people.find((p) => p.name.toLowerCase() === name.toLowerCase() && p.name !== current);
		if (taken) throw refuse('invalid_input', `There is already a person called ${taken.name}.`);
		return name;
	}

	private checkUsernames(usernames: string[], into?: string): void {
		for (const username of usernames) {
			if (!this.source.record(username).record.known) throw refuse('not_found', `Nothing is stored for ${username}.`);
			const owner = this.personOf(username);
			if (owner !== null && owner !== into) {
				throw refuse('invalid_input', `${username} is already part of ${owner}. Remove it there first.`);
			}
		}
	}

	create(raw: string, usernames: string[]): string {
		const name = this.checkName(raw);
		this.checkUsernames(usernames);
		this.people.push({ name, usernames: [...new Set(usernames)], profile: null, builtAt: null });
		return name;
	}

	rename(name: string, raw: string): string {
		const person = this.find(name);
		person.name = this.checkName(raw, name);
		return person.name;
	}

	remove(name: string): string[] {
		const person = this.find(name);
		this.people = this.people.filter((p) => p !== person);
		return person.usernames;
	}

	link(name: string, usernames: string[]): void {
		const person = this.find(name);
		this.checkUsernames(usernames, name);
		person.usernames = [...new Set([...person.usernames, ...usernames])];
	}

	unlink(name: string, username: string): void {
		const person = this.find(name);
		person.usernames = person.usernames.filter((entry) => entry !== username);
	}

	/** Two usernames whose profiles hold one email address, as the engine
	 * compares the pages' own. */
	suggestions(): LinkSuggestion[] {
		const holders = new Map<string, { username: string; site_name: string }[]>();
		for (const { username } of this.source.cases()) {
			const { record } = this.source.record(username);
			if (!record.known || !record.profile) continue;
			const { profile } = record;
			const seen = new Set<string>();
			for (const item of profile.provenance.filter((entry) => entry.field === 'email')) {
				const address = item.value.trim().toLowerCase();
				const site = profile.source_decisions.find((decision) => decision.site_id === item.source_site_ids[0]);
				if (!site || seen.has(address)) continue;
				seen.add(address);
				holders.set(address, [...(holders.get(address) ?? []), { username, site_name: site.site_name }]);
			}
		}
		const found: LinkSuggestion[] = [];
		for (const [address, list] of holders) {
			const sorted = [...list].sort((a, b) => codePointCompare(a.username, b.username));
			sorted.forEach((a, i) => {
				for (const b of sorted.slice(i + 1)) {
					const first_person = this.personOf(a.username);
					const second_person = this.personOf(b.username);
					if (first_person !== null && first_person === second_person) continue;
					found.push({
						first: a.username,
						second: b.username,
						first_person,
						second_person,
						reasons: [
							{
								username: a.username,
								site_name: a.site_name,
								text: `${a.site_name} (${a.username}) and ${b.site_name} (${b.username}) both show ${address}`
							}
						]
					});
				}
			});
		}
		return found;
	}
}
