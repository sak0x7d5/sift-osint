// What the Library screen shows, worked out from one username's record and
// extractions. Pure functions, so the rules are unit-tested apart from the
// markup. The rules are carried from the terminal UI's RESULTS tab:
//
// - Sites: hits first, then the sites that gave no answer, each by name. A
//   hit is annotated with its confidence when that is not Confirmed, and with
//   "fast check" when it was fetched over plain HTTP (weaker evidence). The
//   unresolved count stays visible even while "found only" hides those rows:
//   "we could not tell" must never read as "nobody was home".
// - Facts: "—" never analysed, "0" analysed and nothing found, N facts. Two
//   different claims, never drawn the same.
// - Extractions: most facts first, then analysed before never analysed, then
//   name. Both ends of that order are the interesting ones.

import { codePointCompare, profileLayout, pyStrip, sourceName, type ProfileLayout } from './profile';
import { statusKind, type StatusKind } from './api/status';
import { NO_CORRECTIONS, type AccountRef } from './corrections';
import type { CaseSummary, CorrectionsView, ProfileSynthesis, SiteExtraction, UsernameRecord } from './api/types';

export type KnownRecord = Extract<UsernameRecord, { known: true }>;

export type FactsCell = { text: string; tone: 'none' | 'zero' | 'some' };

export function factsCell(extraction: SiteExtraction | undefined): FactsCell {
	if (!extraction || extraction.facts === null) return { text: '—', tone: 'none' };
	if (extraction.fact_count === 0) return { text: '0', tone: 'zero' };
	return { text: String(extraction.fact_count), tone: 'some' };
}

export type SiteRow = {
	key: string;
	kind: StatusKind;
	hit: boolean;
	site_name: string;
	/** "" when the row has no link. */
	url: string;
	facts: FactsCell;
	/** Hits: `Probable`, `fast check`. */
	annotations: string[];
	/** Unresolved rows: `inconclusive; fast check; Connection timed out`. */
	detail: string;
	/** As stored: "http", "browser", ... or null. */
	transport: string | null;
	/** Whose account it is; only in a person's record. */
	username?: string;
};

/** Hits, then (unless found only) unresolved rows. The record already holds
 * both lists sorted by name the way the CLI sorts them (case-insensitive), so
 * that order is kept rather than re-derived. */
export function siteRows(
	record: KnownRecord,
	extractions: readonly SiteExtraction[],
	foundOnly: boolean
): SiteRow[] {
	const bySite = new Map(extractions.map((extraction) => [sourceName(extraction), extraction]));
	const rows: SiteRow[] = record.accounts.map((account, i) => {
		const annotations: string[] = [];
		if (account.confidence && account.confidence !== 'Confirmed') annotations.push(account.confidence);
		if (account.transport === 'http') annotations.push('fast check');
		return {
			key: `hit-${i}`,
			kind: 'found',
			hit: true,
			site_name: account.site_name,
			url: account.url,
			facts: factsCell(bySite.get(sourceName(account))),
			annotations,
			detail: '',
			transport: account.transport,
			username: account.username
		};
	});
	if (!foundOnly) {
		record.unresolved.forEach((entry, i) => {
			let detail = entry.reason;
			// Often the whole explanation for an inconclusive result, so first.
			if (entry.transport === 'http') detail += '; fast check';
			if (entry.context) detail += `; ${entry.context}`;
			rows.push({
				key: `unresolved-${i}`,
				kind: statusKind(entry.status),
				hit: false,
				site_name: entry.site_name,
				url: entry.url,
				facts: { text: '', tone: 'none' },
				annotations: [],
				detail,
				transport: entry.transport,
				username: entry.username
			});
		});
	}
	return rows;
}

/** The line above the Sites table. With rows hidden, the hidden count comes
 * first and is the loud part. */
export function sitesCountLine(found: number, unresolved: number, foundOnly: boolean): { hidden: boolean; text: string } {
	if (unresolved > 0 && foundOnly) {
		return { hidden: true, text: `${unresolved} unresolved hidden · ${found} found` };
	}
	return { hidden: false, text: `${found} found · ${unresolved} unresolved` };
}

export function sitesEmptyText(foundOnly: boolean, unresolved: number): string {
	if (foundOnly && unresolved > 0) {
		return `no accounts found — ${unresolved} ${unresolved === 1 ? 'site' : 'sites'} gave no answer; turn off "found only" (F) to see them`;
	}
	return 'no accounts found';
}

export function sortExtractions(extractions: readonly SiteExtraction[]): SiteExtraction[] {
	return [...extractions].sort(
		(a, b) =>
			b.fact_count - a.fact_count ||
			Number(a.facts === null) - Number(b.facts === null) ||
			codePointCompare(a.site_name.toLowerCase(), b.site_name.toLowerCase())
	);
}

export function extractionSummary(extractions: readonly SiteExtraction[]): {
	withFacts: number;
	empty: number;
	never: number;
} {
	const withFacts = extractions.filter((e) => e.fact_count > 0).length;
	const analysed = extractions.filter((e) => e.facts !== null).length;
	return { withFacts, empty: analysed - withFacts, never: extractions.length - analysed };
}

/** The reasoning, one clause per line (the prompt asks for `;`-separated
 * clauses in page order). `skip…` clauses are marked so they can be dimmed.
 * Trimmed with Python's whitespace set, as the terminal UI's extraction view
 * does (`part.strip()`), so both count the same clauses. */
export function reasoningClauses(reasoning: string): { text: string; skipped: boolean }[] {
	const clauses = reasoning
		.split(';')
		.map((part) => pyStrip(part))
		.filter((part) => part !== '');
	return (clauses.length > 0 ? clauses : [reasoning]).map((text) => ({
		text,
		skipped: text.toLowerCase().startsWith('skip')
	}));
}

/** How many stored extractions a model other than the configured one wrote.
 * Rows with no recorded model are not counted: nothing says which made them. */
export function otherModelCount(
	models: readonly { model: string | null; count: number }[],
	configured: string | undefined
): number {
	if (!configured) return 0;
	return models.filter((entry) => entry.model !== null && entry.model !== configured).reduce((sum, entry) => sum + entry.count, 0);
}

/** The found accounts' links, one per line, as Copy found links copies them.
 * An account the user marked Not them is left out. */
export function foundLinks(record: KnownRecord, corrections: CorrectionsView = NO_CORRECTIONS): string[] {
	const wrong = new Set(corrections.accounts.filter((account) => account.state === 'not_them').map(sourceName));
	return record.accounts.filter((account) => account.url !== '' && !wrong.has(sourceName(account))).map((account) => account.url);
}

/** A count this build may not know: "unknown", never a made-up 0. */
export function countText(value: number, known: boolean): string {
	return known ? String(value) : 'unknown';
}

// ---------------------------------------------------------------- sections

/** The record's tabs, in order. Their names live ONLY in SECTION_LABELS, so a
 * rename (owner choice 9.4) is a one-line change there. */
export const SECTIONS = ['profile', 'accounts', 'evidence'] as const;
export type Section = (typeof SECTIONS)[number];

export const SECTION_LABELS: Record<Section, string> = {
	profile: 'Profile',
	accounts: 'Accounts',
	evidence: 'Evidence'
};

/** The old `?section=` names keep working. */
const SECTION_ALIASES: Record<string, Section> = { sites: 'accounts', extractions: 'evidence' };

/** `?section=` to a tab. With no (or an unknown) value the record opens on
 * Profile when a profile is stored (readable or not: the Profile tab is where
 * the unreadable one is explained), else on Accounts. */
export function sectionFrom(raw: string | null, hasProfile = false): Section {
	const value = raw ?? '';
	if ((SECTIONS as readonly string[]).includes(value)) return value as Section;
	const alias = Object.hasOwn(SECTION_ALIASES, value) ? SECTION_ALIASES[value] : undefined;
	if (alias) return alias;
	return hasProfile ? 'profile' : 'accounts';
}

/** Ctrl+Left / Ctrl+Right: previous / next section, wrapping. */
export function stepSection(current: Section, step: 1 | -1): Section {
	const index = SECTIONS.indexOf(current);
	return SECTIONS[(index + step + SECTIONS.length) % SECTIONS.length]!;
}

/** Single-letter keys act only when no text box has focus. */
export function isTyping(target: EventTarget | null): boolean {
	if (!(target instanceof HTMLElement)) return false;
	if (target.isContentEditable) return true;
	if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
	if (target instanceof HTMLInputElement) {
		return !['checkbox', 'radio', 'button', 'submit', 'reset', 'range', 'color', 'file'].includes(target.type);
	}
	return false;
}

// ------------------------------------------------------- Accounts filters

/** The kinds a record can hold rows for, in the fixed counter order. Absent
 * is not here: the stored record has no absent rows, so absent is a count
 * (sites checked minus rows), never a filter (TAURI_UI_DESIGN.md 7.2). */
export const FILTER_KINDS = ['found', 'inconclusive', 'blocked', 'rejected'] as const satisfies readonly StatusKind[];
export type FilterKind = (typeof FILTER_KINDS)[number];

export type KindCounts = Record<FilterKind, number>;

export function kindCounts(record: KnownRecord): KindCounts {
	const counts: KindCounts = { found: record.accounts.length, inconclusive: 0, blocked: 0, rejected: 0 };
	for (const entry of record.unresolved) {
		const kind = statusKind(entry.status);
		// A stored unresolved row is never absent; if one ever says so it is
		// still a row we could not use, which is what inconclusive means here.
		if (kind === 'blocked') counts.blocked += 1;
		else if (kind === 'rejected') counts.rejected += 1;
		else counts.inconclusive += 1;
	}
	return counts;
}

/** The kind a row is filtered under (an unresolved row is never "absent"). */
export function filterKindOf(kind: StatusKind): FilterKind {
	return kind === 'absent' ? 'inconclusive' : kind;
}

/** The default view: found only. */
export const FOUND_ONLY: ReadonlySet<FilterKind> = new Set<FilterKind>(['found']);

export function isFoundOnly(shown: ReadonlySet<FilterKind>): boolean {
	return shown.size === 1 && shown.has('found');
}

/** Press or release one kind. The last visible kind cannot be released (the
 * table would show nothing and say nothing): the same set comes back. */
export function toggleKind(shown: ReadonlySet<FilterKind>, kind: FilterKind): ReadonlySet<FilterKind> {
	const next = new Set(shown);
	if (next.has(kind)) {
		if (next.size === 1) return shown;
		next.delete(kind);
	} else next.add(kind);
	return next;
}

/** `F`: found only, or back to every kind that has rows. */
export function flipFoundOnly(shown: ReadonlySet<FilterKind>, counts: KindCounts): ReadonlySet<FilterKind> {
	if (!isFoundOnly(shown)) return FOUND_ONLY;
	const all = new Set<FilterKind>(FILTER_KINDS.filter((kind) => counts[kind] > 0));
	all.add('found');
	return all;
}

/** Hits, then the unresolved rows, filtered to the pressed kinds. */
export function accountRows(
	record: KnownRecord,
	extractions: readonly SiteExtraction[],
	shown: ReadonlySet<FilterKind>
): SiteRow[] {
	return siteRows(record, extractions, false).filter((row) => shown.has(filterKindOf(row.kind)));
}

/** The KPI qualifier: "6 inconclusive · 4 blocked". */
export function unresolvedBreakdown(counts: KindCounts): string {
	const parts = (['inconclusive', 'blocked', 'rejected'] as const)
		.filter((kind) => counts[kind] > 0)
		.map((kind) => `${counts[kind]} ${kind}`);
	return parts.length > 0 ? parts.join(' · ') : 'every site gave an answer';
}

/** Rows (hits and unresolved) fetched over plain HTTP: their pages may be incomplete. */
export function withoutBrowserCount(record: KnownRecord): number {
	return (
		record.accounts.filter((a) => a.transport === 'http').length +
		record.unresolved.filter((u) => u.transport === 'http').length
	);
}

/** "1.3%": one decimal under 10 %, none above; "—" with no sites checked. */
export function hitRate(found: number, checked: number): string {
	if (checked <= 0) return '—';
	const pct = (found / checked) * 100;
	if (found <= 0) return '0%';
	if (pct < 0.1) return '<0.1%';
	return `${pct < 10 ? pct.toFixed(1) : String(Math.round(pct))}%`;
}

/** An address cut in the middle, so the host and the username both stay
 * visible: `https://www.reddit.com/user/av…tone/`. By code point, so a
 * surrogate pair is never split. */
export function middleTruncate(text: string, max = 44): string {
	const chars = Array.from(text);
	if (chars.length <= max) return text;
	const keep = max - 1;
	const head = Math.ceil(keep * 0.62);
	const tail = keep - head;
	return `${chars.slice(0, head).join('')}…${chars.slice(chars.length - tail).join('')}`;
}

// ------------------------------------------------------------------ facts

/** Field names for people. The raw key stays reachable (a tooltip on the
 * label); a key not listed reads as itself with spaces, first letter capital. */
export const FIELD_LABELS: Record<string, string> = {
	full_name: 'Full name',
	bio: 'Bio',
	roles: 'Roles',
	organizations: 'Organizations',
	location: 'Location',
	languages: 'Languages',
	usernames: 'Usernames',
	aliases: 'Aliases',
	url: 'Websites',
	email: 'Email',
	phone: 'Phone',
	skills: 'Skills',
	interests: 'Interests',
	communities: 'Communities',
	projects: 'Projects',
	pronouns: 'Pronouns'
};

export function fieldLabel(field: string): string {
	if (Object.hasOwn(FIELD_LABELS, field)) return FIELD_LABELS[field] ?? field;
	const spaced = field.replaceAll('_', ' ').trim();
	if (spaced === '') return field;
	return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

/** Distinct fields across CONFIDENT and UNSURE, and how many are confident. */
export function profileFieldCounts(layout: ProfileLayout): { fields: number; confident: number; values: number } {
	const fields = new Set<string>();
	let confident = 0;
	let values = 0;
	for (const section of layout.sections) {
		for (const row of section.rows) {
			fields.add(row.field);
			values += row.entries.length;
			if (section.tone === 'strong') confident += 1;
		}
	}
	return { fields: fields.size, confident, values };
}

/** The Facts KPI: from the stored profile when there is one, else from the
 * per-site extractions, else said to be unknown. Never a made-up 0. */
export function factsKpi(
	layout: ProfileLayout | null,
	extractions: readonly SiteExtraction[] | null
): { value: string; qualifier: string } {
	if (layout) {
		const counts = profileFieldCounts(layout);
		return {
			value: String(counts.fields),
			qualifier: `${counts.fields === 1 ? 'field' : 'fields'} · ${counts.confident} confident`
		};
	}
	if (extractions === null) return { value: '—', qualifier: 'not read yet' };
	const analysed = extractions.filter((e) => e.facts !== null);
	if (analysed.length === 0) return { value: '—', qualifier: 'no page analysed yet' };
	const total = analysed.reduce((sum, e) => sum + e.fact_count, 0);
	return {
		value: String(total),
		qualifier: `${total === 1 ? 'fact' : 'facts'} from ${analysed.length} analysed ${analysed.length === 1 ? 'page' : 'pages'} · no profile`
	};
}

export type PreviewFact = { field: string; label: string; value: string };

/** The Library preview: the first `limit` CONFIDENT values in profile order
 * (the synthesis has no ranking, so nothing is "top"), and how many more. */
export function previewFacts(profile: ProfileSynthesis, limit = 3): { facts: PreviewFact[]; more: number } {
	const layout = profileLayout(profile);
	const confident = layout.sections.find((s) => s.tone === 'strong');
	const all: PreviewFact[] = (confident?.rows ?? []).flatMap((row) =>
		row.entries.map((entry) => ({ field: row.field, label: fieldLabel(row.field), value: entry.value }))
	);
	return { facts: all.slice(0, limit), more: Math.max(0, all.length - limit) };
}

export type RailSite = { name: string; url: string | null; facts: number; noBrowser: boolean };

/** Site name to its stored address, from the source decisions (first wins). */
export function sourceUrls(profile: ProfileSynthesis): Map<string, string | null> {
	const urls = new Map<string, string | null>();
	for (const decision of profile.source_decisions) {
		const name = sourceName(decision);
		if (!urls.has(name)) urls.set(name, decision.site_url);
	}
	return urls;
}

/** A source's shown name to the account it is, as a correction names it. */
export function sourceAccounts(profile: ProfileSynthesis): Map<string, AccountRef> {
	return new Map(profile.source_decisions.map(({ site_name, username }) => [sourceName({ site_name, username }), { site_name, username }]));
}

/** The Sources rail (TAURI_UI_DESIGN.md 7.2, "every contributing site with
 * its fact count"): each site at least one shown value cites, with how many
 * it cites, most first, then by name. A site the synthesis decided on but
 * that no shown value cites is not a source and is left out (the Accounts tab
 * lists every found site), so the rail's count is exactly the "sites with
 * facts" the build card names. A cited id with no decision (`site 7`) is kept,
 * without an address. This order is a count, not a judgement of the sites:
 * the FACTS layout (`profileLayout`) is untouched by it. */
export function sourceRail(profile: ProfileSynthesis, layout: ProfileLayout, record?: KnownRecord): RailSite[] {
	const counts = new Map<string, number>();
	for (const section of layout.sections) {
		for (const row of section.rows) {
			for (const entry of row.entries) {
				for (const name of entry.sources) counts.set(name, (counts.get(name) ?? 0) + 1);
			}
		}
	}
	const http = new Set((record?.accounts ?? []).filter((a) => a.transport === 'http').map(sourceName));
	const urls = sourceUrls(profile);
	const seen = new Set<string>();
	const rail: RailSite[] = [];
	for (const decision of profile.source_decisions) {
		const name = sourceName(decision);
		if (seen.has(name)) continue;
		seen.add(name);
		rail.push({ name, url: urls.get(name) ?? null, facts: counts.get(name) ?? 0, noBrowser: http.has(name) });
	}
	for (const [name, facts] of counts) {
		if (!seen.has(name)) rail.push({ name, url: null, facts, noBrowser: http.has(name) });
	}
	return rail
		.filter((site) => site.facts > 0)
		.sort((a, b) => b.facts - a.facts || a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
}

// ---------------------------------------------------------------- Library

export type CaseSort = 'scanned' | 'found' | 'name';

export const CASE_SORTS: readonly { id: CaseSort; label: string }[] = [
	{ id: 'scanned', label: 'Last scanned' },
	{ id: 'found', label: 'Found' },
	{ id: 'name', label: 'Name' }
];

function scannedMs(value: string | null): number {
	if (!value) return Number.NEGATIVE_INFINITY;
	const ms = new Date(value).getTime();
	return Number.isNaN(ms) ? Number.NEGATIVE_INFINITY : ms;
}

/** Filter (case-insensitive substring), then sort. Ties fall back to the name. */
export function shownCases(cases: readonly CaseSummary[], filter: string, sort: CaseSort): CaseSummary[] {
	const needle = filter.trim().toLowerCase();
	const kept = needle === '' ? [...cases] : cases.filter((c) => c.username.toLowerCase().includes(needle));
	const byName = (a: CaseSummary, b: CaseSummary) =>
		codePointCompare(a.username.toLowerCase(), b.username.toLowerCase()) || codePointCompare(a.username, b.username);
	if (sort === 'name') return kept.sort(byName);
	if (sort === 'found') return kept.sort((a, b) => b.counts.found - a.counts.found || byName(a, b));
	return kept.sort((a, b) => scannedMs(b.last_scanned_at) - scannedMs(a.last_scanned_at) || byName(a, b));
}

export type LibraryOverview = {
	usernames: number;
	found: number;
	profiles: number;
	/** null while any case cannot say (this build): the cell is then not shown. */
	pending: number | null;
};

export function libraryOverview(cases: readonly CaseSummary[]): LibraryOverview {
	let pending: number | null = cases.length > 0 ? 0 : null;
	for (const c of cases) {
		pending = pending === null || c.pending_analysis === null ? null : pending + c.pending_analysis;
	}
	return {
		usernames: cases.length,
		found: cases.reduce((sum, c) => sum + c.counts.found, 0),
		profiles: cases.filter((c) => c.profile === 'built').length,
		pending
	};
}

export const PROFILE_CHIP: Record<CaseSummary['profile'], string> = {
	built: 'Built',
	none: 'None',
	unreadable: 'Unreadable'
};
