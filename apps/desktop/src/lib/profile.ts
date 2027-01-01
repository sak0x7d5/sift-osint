// The stored profile laid out the way the CLI's `render_profile`
// (sift_osint/notify.py) draws it, as data for ProfileView. Same order, same
// rules, nothing reordered, ranked, capped or hidden -- the synthesis decides
// content, this only arranges it:
//
//  1. Notes above the values: the "no anchors" caveat on an unanchored
//     profile, or the colour key on an anchored one.
//  2. ANCHORS: field, value, qualifier.
//  3. CONFIDENT, then UNSURE, as two headed sections. Field name once per
//     group, fields alphabetical, values in the order the synthesis stored
//     them. A value present in both appears once, under CONFIDENT.
//  4. MATCHING, anchored profiles only.
//  5. Footnotes: the stored warnings, counted, expandable.
//
// Sources: `3 sites: A, B +1` (at most two names), or every `Name - URL` when
// all sources are asked for. A site id with no source decision reads `site <id>`.

import type { ProfileSynthesis } from './api/types';

/** The anchor caveat as the synthesis stores it. The renderer states the
 * caveat itself for every unanchored profile, so this warning is dropped
 * rather than shown twice. Must match profile_synthesis.py exactly. */
export const AGGREGATE_ANCHOR_WARNING =
	'No anchor was supplied. Values may describe different people who use the same username.';

/** The older wording of the pending-pages warning, still on stored profiles:
 * shown as a count instead of a list of ids. */
const LEGACY_PENDING_PREFIX = 'Pass-one extraction is still pending for site ids: ';

/** Sources that only say "typed into this app or the command line". */
const INTERNAL_ANCHOR_SOURCES = new Set(['command_line', 'user_interface']);
const DEFAULT_ANCHOR_TRUST = 'strong';

export function pendingPagesWarning(count: number): string {
	if (count === 1) {
		return '1 stored page has not been analysed yet, so this profile leaves it out. Analysing it re-fetches nothing.';
	}
	return `${count} stored pages have not been analysed yet, so this profile leaves them out. Analysing them re-fetches nothing.`;
}

export function readableWarning(warning: string): string {
	if (warning.startsWith(LEGACY_PENDING_PREFIX)) {
		const ids = warning.slice(LEGACY_PENDING_PREFIX.length).split(',');
		// `if i.strip()` in profile_synthesis.py, so Python's whitespace set.
		return pendingPagesWarning(ids.filter((id) => pyStrip(id) !== '').length);
	}
	return warning;
}

export type ProfileEntry = { value: string; sources: string[] };
export type ProfileRow = { field: string; entries: ProfileEntry[] };
export type ProfileSection = { heading: 'CONFIDENT' | 'UNSURE'; tone: 'strong' | 'unsure'; rows: ProfileRow[] };
export type AnchorRow = { field: string; value: string; qualifier: string };
export type MatchingRow = { label: string; sites: string[] };

export type ProfileLayout = {
	anchored: boolean;
	/** "[!] No anchors used, ..." above the values. */
	caveat: boolean;
	/** The colour key above the values (anchored profiles). */
	matchKey: boolean;
	anchors: AnchorRow[];
	sections: ProfileSection[];
	matching: MatchingRow[];
	/** The footnotes, already readable; counted, expandable. */
	notes: string[];
	/** Nothing to draw: "No profile facts were available" plus the notes. */
	empty: boolean;
};

/** Python's `sorted()` on strings: by code point. */
export function codePointCompare(a: string, b: string): number {
	const left = Array.from(a);
	const right = Array.from(b);
	const length = Math.min(left.length, right.length);
	for (let i = 0; i < length; i++) {
		const diff = (left[i]!.codePointAt(0) ?? 0) - (right[i]!.codePointAt(0) ?? 0);
		if (diff !== 0) return diff;
	}
	return left.length - right.length;
}

/** Exactly the characters Python's `str.strip()` (no argument) removes. Not
 * JavaScript's `\s` / `.trim()`: those also strip U+FEFF and miss U+0085 and
 * U+001C-U+001F, so a value would be kept or dropped differently from the
 * CLI. Produced by Python 3.13.13 itself, not from memory:
 *
 *   py -3.13 -I -c "import sys; print(' '.join('U+%04X' % c for c in
 *     range(sys.maxunicode + 1) if (chr(c) + 'x').strip() == 'x'
 *     and chr(c) != 'x'))"
 *
 * U+0009-000D U+001C-001F U+0020 U+0085 U+00A0 U+1680 U+2000-200A U+2028
 * U+2029 U+202F U+205F U+3000 -- 29 characters. Not U+FEFF, not U+200B. */
const PY_WHITESPACE =
	'\u0009-\u000d\u001c-\u001f \u0085   -     　';
const PY_STRIP = new RegExp(`^[${PY_WHITESPACE}]+|[${PY_WHITESPACE}]+$`, 'g');

/** Python's `str.strip()`. */
export function pyStrip(text: string): string {
	return text.replace(PY_STRIP, '');
}

function anchorQualifier(anchor: ProfileSynthesis['anchors'][number]): string {
	const parts: string[] = [];
	if (anchor.trust !== DEFAULT_ANCHOR_TRUST) parts.push(String(anchor.trust));
	if (anchor.source && !INTERNAL_ANCHOR_SOURCES.has(anchor.source)) parts.push(anchor.source);
	return parts.join(' · ');
}

/** A source's name as shown. In a person's profile the same site can be there
 * once per username, so it says whose page it was. */
export function sourceName(source: { site_name: string; username?: string }): string {
	return source.username === undefined ? source.site_name : `${source.site_name} · ${source.username}`;
}

export function profileLayout(profile: ProfileSynthesis, showSources = false): ProfileLayout {
	const siteNames = new Map<number, string>();
	const siteUrls = new Map<number, string>();
	for (const decision of profile.source_decisions) {
		const name = sourceName(decision);
		siteNames.set(decision.site_id, name);
		siteUrls.set(decision.site_id, decision.site_url ? `${name} - ${decision.site_url}` : name);
	}
	// Last entry wins for a repeated (field, value), as a Python dict does.
	const provenance = new Map<string, ProfileSynthesis['provenance'][number]>();
	for (const item of profile.provenance) provenance.set(`${item.field}\u0000${item.value}`, item);

	const anchored = profile.mode === 'anchored';
	const seen = new Set<string>();
	const sections: ProfileSection[] = [];
	const lookup = showSources ? siteUrls : siteNames;

	const parts: [ProfileSection['heading'], ProfileSection['tone'], Record<string, unknown>][] = [
		['CONFIDENT', 'strong', profile.strong_profile ?? {}],
		['UNSURE', 'unsure', profile.unsure_profile ?? {}]
	];
	for (const [heading, tone, valuesByField] of parts) {
		const display = new Map<string, ProfileEntry[]>();
		for (const [field, rawValues] of Object.entries(valuesByField)) {
			const values: unknown[] = Array.isArray(rawValues) ? rawValues : [rawValues];
			for (const rawValue of values) {
				if (typeof rawValue !== 'string') continue;
				const value = pyStrip(rawValue);
				const key = `${field}\u0000${value}`;
				if (value === '' || seen.has(key)) continue;
				seen.add(key);
				const item = provenance.get(`${field}\u0000${rawValue}`) ?? provenance.get(key);
				const labels = item ? item.source_site_ids.map((id) => lookup.get(id) ?? `site ${id}`) : [];
				const entries = display.get(field) ?? [];
				entries.push({ value, sources: [...new Set(labels)] });
				display.set(field, entries);
			}
		}
		if (display.size === 0) continue;
		const rows = [...display.keys()]
			.sort(codePointCompare)
			.map((field) => ({ field, entries: display.get(field) ?? [] }));
		sections.push({ heading, tone, rows });
	}

	const matching: MatchingRow[] = [];
	if (anchored) {
		const groups: [string, (d: ProfileSynthesis['source_decisions'][number]) => boolean][] = [
			['strong matches', (d) => d.identity_status === 'strong_match'],
			['unsure matches', (d) => d.identity_status === 'unsure'],
			['excluded', (d) => d.disposition === 'excluded'],
			['failed', (d) => d.disposition === 'failed']
		];
		for (const [label, predicate] of groups) {
			const sites = profile.source_decisions.filter(predicate).map(sourceName);
			if (sites.length > 0) matching.push({ label, sites });
		}
	}

	const anchors = profile.anchors.map((anchor) => ({
		field: String(anchor.field),
		value: String(anchor.value),
		qualifier: anchorQualifier(anchor)
	}));

	const caveat = !anchored && sections.length > 0;
	const notes = profile.warnings
		.filter((warning) => !(caveat && warning === AGGREGATE_ANCHOR_WARNING))
		.map(readableWarning);

	return {
		anchored,
		caveat,
		matchKey: anchored && sections.length > 0,
		anchors,
		sections,
		matching,
		notes,
		empty: anchors.length === 0 && sections.length === 0 && matching.length === 0
	};
}

/** `3 sites: A, B +1` (`_format_sources`, limit 2). */
export function formatSources(names: readonly string[], limit = 2): string {
	if (names.length === 0) return '';
	const noun = names.length === 1 ? 'site' : 'sites';
	const shown = names.slice(0, limit);
	const remainder = names.length - shown.length;
	return `${names.length} ${noun}: ${shown.join(', ')}${remainder > 0 ? ` +${remainder}` : ''}`;
}

/** A fact that looks like a web address gets an explicit Open button. The
 * whole value must be the address -- no trimming, no whitespace or control
 * characters anywhere -- so the text shown is exactly the text sent to
 * `open_external` (which refuses control characters again). */
export function looksLikeUrl(value: string): boolean {
	return /^https?:\/\/[^\s\u0000-\u001f\u007f-\u009f]+$/i.test(value) && pyStrip(value) === value;
}
