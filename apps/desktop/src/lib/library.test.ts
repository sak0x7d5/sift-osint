// The Library's rules, against the engine fixtures and the CLI's own output
// for the same database (tests/golden/show/*.out).

import { describe, expect, it } from 'vitest';
import { FIXTURES } from './api/mock';
import type { CaseSummary, ProfileSynthesis, RecordView, SiteExtraction } from './api/types';
import {
	FILTER_KINDS,
	FOUND_ONLY,
	PROFILE_CHIP,
	SECTIONS,
	SECTION_LABELS,
	accountRows,
	countText,
	extractionSummary,
	factsKpi,
	fieldLabel,
	flipFoundOnly,
	foundLinks,
	hitRate,
	isFoundOnly,
	kindCounts,
	libraryOverview,
	middleTruncate,
	otherModelCount,
	previewFacts,
	reasoningClauses,
	sectionFrom,
	shownCases,
	siteRows,
	sitesCountLine,
	sitesEmptyText,
	sortExtractions,
	sourceRail,
	stepSection,
	toggleKind,
	unresolvedBreakdown,
	withoutBrowserCount,
	type KnownRecord
} from './library';
import {
	AGGREGATE_ANCHOR_WARNING,
	formatSources,
	looksLikeUrl,
	profileLayout,
	pyStrip,
	readableWarning
} from './profile';

const { record: goldenRecord, facts: goldenFacts } = FIXTURES['record.golden_user.json'] as RecordView;
const golden = goldenRecord as KnownRecord;
const goldenExtractions = FIXTURES['extractions.golden_user.json'] as SiteExtraction[];
const nonAscii = (FIXTURES['record.user2_nonascii.json'] as RecordView).record as KnownRecord;

describe('Sites', () => {
	it('lists hits first, then unresolved rows, with the CLI annotations', () => {
		const rows = siteRows(golden, goldenExtractions, false);
		expect(rows.map((r) => [r.kind, r.site_name])).toEqual([
			['found', 'ExampleSite Alpha'],
			['found', 'ExampleSite Beta'],
			['found', 'ExampleSite Gamma'],
			['found', 'ExampleSite Theta'],
			['inconclusive', 'ExampleSite Epsilon'],
			['rejected', 'ExampleSite Eta'],
			['blocked', 'ExampleSite Zeta']
		]);
		expect(rows[1]!.annotations).toEqual(['Probable', 'fast check']);
		expect(rows[0]!.annotations).toEqual([]);
		expect(rows.map((r) => r.facts.text).slice(0, 4)).toEqual(['3', '2', '—', '1']);
		expect(rows[4]!.detail).toBe('inconclusive; Connection timed out');
	});

	it('a null confidence is not an annotation; http transport is', () => {
		const cafe = siteRows(nonAscii, [], true).find((r) => r.site_name === 'Café Münch');
		expect(cafe?.annotations).toEqual(['fast check']);
		const iota = siteRows(nonAscii, [], false).find((r) => r.site_name === 'ExampleSite Iota');
		expect(iota?.detail).toBe('inconclusive; fast check; response matched neither side of the rule');
	});

	it('found only hides unresolved rows but never their count', () => {
		expect(siteRows(golden, goldenExtractions, true).every((r) => r.hit)).toBe(true);
		expect(sitesCountLine(4, 3, true)).toEqual({ hidden: true, text: '3 unresolved hidden · 4 found' });
		expect(sitesCountLine(4, 3, false)).toEqual({ hidden: false, text: '4 found · 3 unresolved' });
		expect(sitesEmptyText(true, 2)).toContain('2 sites gave no answer');
		expect(sitesEmptyText(false, 2)).toBe('no accounts found');
	});

	it('copies the found links', () => {
		expect(foundLinks(golden)).toEqual([
			'https://alpha.example.com/golden_user',
			'https://beta.example.com/u/golden_user',
			'https://gamma.example.com/golden_user',
			'https://theta.example.com/golden_user'
		]);
	});

	it('an unknown count is "unknown", never 0', () => {
		expect(countText(0, false)).toBe('unknown');
		expect(countText(0, true)).toBe('0');
	});
});

describe('Extractions', () => {
	it('sorts by facts, then analysed before never analysed, then name', () => {
		const extra: SiteExtraction = { ...goldenExtractions[2]!, site_id: 99, site_name: 'aaa empty', facts: {}, fact_count: 0 };
		const sorted = sortExtractions([...goldenExtractions, extra]).map((e) => e.site_name);
		expect(sorted).toEqual(['ExampleSite Alpha', 'ExampleSite Beta', 'ExampleSite Theta', 'aaa empty', 'ExampleSite Gamma']);
		expect(extractionSummary([...goldenExtractions, extra])).toEqual({ withFacts: 3, empty: 1, never: 1 });
	});

	it('splits reasoning into clauses and marks skips', () => {
		expect(reasoningClauses('include A as x; skip the footer;  ')).toEqual([
			{ text: 'include A as x', skipped: false },
			{ text: 'skip the footer', skipped: true }
		]);
		expect(reasoningClauses(';')).toEqual([{ text: ';', skipped: false }]);
	});

	it('counts extractions from a model other than the configured one', () => {
		expect(otherModelCount(golden.extraction_models, 'golden-model-q4')).toBe(2);
		expect(otherModelCount(golden.extraction_models, undefined)).toBe(0);
		expect(otherModelCount([{ model: null, count: 5 }], 'm')).toBe(0);
	});
});

describe('sections', () => {
	it('reads ?section=, keeps the old names as aliases, and wraps with Ctrl+Left/Right', () => {
		expect(SECTIONS).toEqual(['profile', 'accounts', 'evidence']);
		expect(sectionFrom('profile')).toBe('profile');
		expect(sectionFrom('accounts', true)).toBe('accounts');
		expect(sectionFrom('sites', true)).toBe('accounts');
		expect(sectionFrom('extractions')).toBe('evidence');
		expect(stepSection('profile', -1)).toBe('evidence');
		expect(stepSection('evidence', 1)).toBe('profile');
		expect(stepSection('profile', 1)).toBe('accounts');
	});

	it('opens on Profile when a profile is stored, else on Accounts', () => {
		expect(sectionFrom(null, true)).toBe('profile');
		expect(sectionFrom(null, false)).toBe('accounts');
		expect(sectionFrom('<script>', true)).toBe('profile');
		expect(sectionFrom('constructor', false)).toBe('accounts');
		expect(sectionFrom('__proto__', false)).toBe('accounts');
	});

	it('names every tab in one label map', () => {
		expect(SECTIONS.map((s) => SECTION_LABELS[s])).toEqual(['Profile', 'Accounts', 'Evidence']);
	});
});

describe('Accounts filters', () => {
	it('counts each kind the record holds rows for; absent is never one', () => {
		expect(kindCounts(golden)).toEqual({ found: 4, inconclusive: 1, blocked: 1, rejected: 1 });
		expect(FILTER_KINDS).not.toContain('absent');
		expect(unresolvedBreakdown(kindCounts(golden))).toBe('1 inconclusive · 1 blocked · 1 rejected');
		expect(unresolvedBreakdown({ found: 2, inconclusive: 0, blocked: 0, rejected: 0 })).toBe('every site gave an answer');
	});

	it('shows found only by default; F flips to every kind with rows and back', () => {
		expect(accountRows(golden, goldenExtractions, FOUND_ONLY).every((r) => r.hit)).toBe(true);
		const all = flipFoundOnly(FOUND_ONLY, kindCounts(golden));
		expect([...all].sort()).toEqual(['blocked', 'found', 'inconclusive', 'rejected']);
		expect(accountRows(golden, goldenExtractions, all)).toHaveLength(7);
		expect(isFoundOnly(flipFoundOnly(all, kindCounts(golden)))).toBe(true);
		// Nothing but found to show: F still leaves found pressed.
		expect([...flipFoundOnly(FOUND_ONLY, { found: 0, inconclusive: 0, blocked: 0, rejected: 0 })]).toEqual(['found']);
	});

	it('never releases the last visible kind', () => {
		expect(toggleKind(FOUND_ONLY, 'found')).toBe(FOUND_ONLY);
		const two = toggleKind(FOUND_ONLY, 'blocked');
		expect([...two].sort()).toEqual(['blocked', 'found']);
		expect([...toggleKind(two, 'found')]).toEqual(['blocked']);
		expect(accountRows(golden, goldenExtractions, new Set(['blocked'])).map((r) => r.site_name)).toEqual([
			'ExampleSite Zeta'
		]);
	});

	it('counts rows fetched without the browser', () => {
		expect(withoutBrowserCount(golden)).toBe(
			golden.accounts.filter((a) => a.transport === 'http').length +
				golden.unresolved.filter((u) => u.transport === 'http').length
		);
	});

	it('writes hit rates and middle-truncated addresses', () => {
		expect(hitRate(9, 700)).toBe('1.3%');
		expect(hitRate(0, 700)).toBe('0%');
		expect(hitRate(1, 5000)).toBe('<0.1%');
		expect(hitRate(5, 10)).toBe('50%');
		expect(hitRate(3, 0)).toBe('—');
		expect(middleTruncate('short', 44)).toBe('short');
		const cut = middleTruncate('https://www.reddit.com/user/avery_stone_the_long_one/', 30);
		expect(Array.from(cut)).toHaveLength(30);
		expect(cut.startsWith('https://www.reddit')).toBe(true);
		expect(cut.endsWith('one/')).toBe(true);
		expect(cut).toContain('…');
		// Never splits a surrogate pair.
		expect(middleTruncate('😀'.repeat(50), 10)).toBe(`${'😀'.repeat(6)}…${'😀'.repeat(3)}`);
	});
});

describe('facts', () => {
	const profile = golden.profile as ProfileSynthesis;

	it('labels fields for people, and falls back to the key', () => {
		expect(fieldLabel('full_name')).toBe('Full name');
		expect(fieldLabel('favourite_tea')).toBe('Favourite tea');
		expect(fieldLabel('constructor')).toBe('Constructor');
		expect(fieldLabel('__proto__')).toBe('Proto');
		expect(fieldLabel('_')).toBe('_');
	});

	it('the preview takes the first strong facts in profile order, and counts the rest', () => {
		expect(previewFacts(goldenFacts)).toEqual({ facts: [{ field: 'full_name', label: 'Full name', value: 'Ada Example' }], more: 0 });
		const all = previewFacts(goldenFacts.map((fact) => ({ ...fact, level: 'strong' as const })));
		expect(all.facts.map((f) => [f.label, f.value])).toEqual([
			['Bio', 'Writes about 日本語'],
			['Bio', 'Plays chess'],
			['Full name', 'Ada Example']
		]);
		expect(all.more).toBe(1);
	});

	it('the Facts KPI comes from the profile, else the extractions, else is unknown', () => {
		expect(factsKpi(goldenFacts, goldenExtractions)).toEqual({ value: '4', qualifier: '1 strong · 3 weak' });
		expect(factsKpi(null, null)).toEqual({ value: '—', qualifier: 'not read yet' });
		expect(factsKpi(null, [])).toEqual({ value: '—', qualifier: 'no page analysed yet' });
		const analysed = goldenExtractions.filter((e) => e.facts !== null);
		const total = analysed.reduce((sum, e) => sum + e.fact_count, 0);
		expect(factsKpi(null, goldenExtractions).value).toBe(String(total));
	});

	it('the Sources rail lists every contributing site, most facts first, then by name', () => {
		const rail = sourceRail(profile, goldenFacts, golden);
		expect(rail.length).toBeGreaterThan(0);
		expect(rail.every((s) => s.facts > 0)).toBe(true);
		for (let i = 1; i < rail.length; i++) {
			const [a, b] = [rail[i - 1]!, rail[i]!];
			expect(a.facts > b.facts || (a.facts === b.facts && a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }) <= 0)).toBe(true);
		}
		// Every cited site is listed, and nothing else.
		const cited = new Set(goldenFacts.flatMap((fact) => fact.sources.map((source) => source.site_name)));
		expect(new Set(rail.map((s) => s.name))).toEqual(cited);
		const alpha = rail.find((s) => s.name === 'ExampleSite Alpha');
		expect(alpha?.facts).toBe(3);
		const beta = rail.find((s) => s.name === 'ExampleSite Beta');
		expect(beta?.noBrowser).toBe(true);
		// An account with no decision is kept, without an address.
		const extra = sourceRail({ ...profile, source_decisions: [] }, goldenFacts, golden);
		expect(extra.map((s) => [s.name, s.url])).toEqual(rail.map((s) => [s.name, null]));
		// What is hidden is not a source of the profile.
		const hidden = goldenFacts.map((fact) => ({ ...fact, level: 'hidden' as const }));
		expect(sourceRail(profile, hidden, golden)).toEqual([]);
	});
});

describe('Library list', () => {
	const cases: CaseSummary[] = [
		{ ...(FIXTURES['list_cases.json'] as CaseSummary[])[0]!, username: 'beta', last_scanned_at: '2026-03-01 12:00:00' },
		{ ...(FIXTURES['list_cases.json'] as CaseSummary[])[1]!, username: 'Alpha', last_scanned_at: '2026-03-02 12:00:00' },
		{ ...(FIXTURES['list_cases.json'] as CaseSummary[])[1]!, username: 'gamma', last_scanned_at: null }
	];

	it('filters by substring, case-insensitively, and sorts three ways', () => {
		expect(shownCases(cases, '', 'scanned').map((c) => c.username)).toEqual(['Alpha', 'beta', 'gamma']);
		expect(shownCases(cases, '', 'name').map((c) => c.username)).toEqual(['Alpha', 'beta', 'gamma']);
		expect(shownCases(cases, '', 'found').map((c) => c.username)).toEqual(['Alpha', 'gamma', 'beta']);
		expect(shownCases(cases, ' ALP ', 'scanned').map((c) => c.username)).toEqual(['Alpha']);
		expect(shownCases(cases, 'zzz', 'scanned')).toEqual([]);
	});

	it('adds the cases up, and leaves "pages waiting" out while any case cannot say', () => {
		const overview = libraryOverview(cases);
		expect(overview).toEqual({ usernames: 3, found: 2 + 4 + 4, profiles: 2, pending: 1 + 2 + 2 });
		const oneUnknown = cases.map((c, i) => (i === 0 ? { ...c, pending_analysis: null } : c));
		expect(libraryOverview(oneUnknown).pending).toBeNull();
		expect(libraryOverview(cases.map((c) => ({ ...c, pending_analysis: 2 }))).pending).toBe(6);
		expect(libraryOverview([]).pending).toBeNull();
		expect(PROFILE_CHIP).toEqual({ built: 'Built', none: 'None', unreadable: 'Unreadable' });
	});
});

describe('profile layout, as `show --profile` prints it', () => {
	const profile = golden.profile as ProfileSynthesis;

	it('matches golden_user.profile.out', () => {
		const layout = profileLayout(profile);
		expect(layout.caveat).toBe(true);
		expect(layout.anchors).toEqual([]);
		expect(layout.matching).toEqual([]);
		expect(layout.sections.map((s) => s.heading)).toEqual(['CONFIDENT']);
		const rows = layout.sections[0]!.rows.flatMap((row) =>
			row.entries.map((entry, i) => [i === 0 ? row.field : '', entry.value, formatSources(entry.sources)])
		);
		expect(rows).toEqual([
			['bio', 'Writes about 日本語', '1 site: ExampleSite Alpha'],
			['', 'Plays chess', '1 site: ExampleSite Beta'],
			['full_name', 'Ada Example', '2 sites: ExampleSite Alpha, ExampleSite Beta'],
			['location', 'Zürich', '1 site: ExampleSite Alpha']
		]);
		// "1 note about how this was built": the stored anchor caveat is dropped.
		expect(layout.notes).toHaveLength(1);
		expect(layout.notes).not.toContain(AGGREGATE_ANCHOR_WARNING);
	});

	it('matches golden_user.sources.out with all sources', () => {
		const layout = profileLayout(profile, true);
		const fullName = layout.sections[0]!.rows.find((r) => r.field === 'full_name');
		expect(fullName?.entries[0]!.sources.join(', ')).toBe(
			'ExampleSite Alpha - https://alpha.example.com/golden_user, ExampleSite Beta - https://beta.example.com/u/golden_user'
		);
	});

	it('dedupes across sections, sorts fields, keeps value order, never caps', () => {
		const layout = profileLayout({
			...profile,
			strong_profile: { zeta: ['b', 'a'], alpha: ' x ' },
			unsure_profile: { alpha: ['x', 'y', 7, ''], zeta: ['c', 'd', 'e'] },
			provenance: [{ field: 'zeta', value: 'b', source_site_ids: [1, 2, 3, 1], origins: [] }],
			source_decisions: [{ site_id: 1, site_name: 'A', site_url: null, disposition: 'aggregated', identity_status: null }]
		});
		const shape = layout.sections.map((s) => [s.heading, s.rows.map((r) => [r.field, r.entries.map((e) => e.value)])]);
		expect(shape).toEqual([
			['CONFIDENT', [['alpha', ['x']], ['zeta', ['b', 'a']]]],
			['UNSURE', [['alpha', ['y']], ['zeta', ['c', 'd', 'e']]]]
		]);
		const b = layout.sections[0]!.rows[1]!.entries[0]!;
		expect(b.sources).toEqual(['A', 'site 2', 'site 3']);
		expect(formatSources(b.sources)).toBe('3 sites: A, site 2 +1');
	});

	it('an empty profile says so, with its notes', () => {
		const layout = profileLayout({ ...profile, strong_profile: {}, unsure_profile: {} });
		expect(layout.empty).toBe(true);
		expect(layout.caveat).toBe(false);
		// No caveat line, so the stored caveat is a note again.
		expect(layout.notes).toContain(AGGREGATE_ANCHOR_WARNING);
	});

	it('anchored: anchors with qualifiers, matching groups', () => {
		const layout = profileLayout({
			...profile,
			mode: 'anchored',
			anchors: [
				{ field: 'email', value: 'a@b', trust: 'strong', source: 'user_interface' },
				{ field: 'name', value: 'Ada', trust: 'context', source: 'case file 7' }
			],
			source_decisions: [
				{ site_id: 1, site_name: 'A', site_url: null, disposition: 'included', identity_status: 'strong_match' },
				{ site_id: 2, site_name: 'B', site_url: null, disposition: 'excluded', identity_status: 'reject' }
			]
		});
		expect(layout.caveat).toBe(false);
		expect(layout.anchors.map((a) => a.qualifier)).toEqual(['', 'context · case file 7']);
		expect(layout.matching).toEqual([
			{ label: 'strong matches', sites: ['A'] },
			{ label: 'excluded', sites: ['B'] }
		]);
	});

	it('rewrites the legacy pending-ids warning as a count', () => {
		expect(readableWarning('Pass-one extraction is still pending for site ids: 1, 2,3')).toMatch(/^3 stored pages/);
		// Python's `i.strip()`: U+0085 is whitespace (an empty id), U+FEFF is not.
		expect(readableWarning('Pass-one extraction is still pending for site ids: 1,\u0085,2')).toMatch(/^2 stored pages/);
		expect(readableWarning('Pass-one extraction is still pending for site ids: 1,﻿,2')).toMatch(/^3 stored pages/);
	});
});

describe("pyStrip is Python's str.strip()", () => {
	it('strips U+0085 (NEL), as Python does and JavaScript trim() does not', () => {
		expect(pyStrip('\u0085x\u0085')).toBe('x');
		expect('\u0085x'.trim()).toBe('\u0085x');
	});

	it('keeps U+FEFF and U+200B, which Python does not strip (JavaScript trim() strips U+FEFF)', () => {
		expect(pyStrip('﻿x﻿')).toBe('﻿x﻿');
		expect(pyStrip('​x')).toBe('​x');
		expect('﻿x'.trim()).toBe('x');
	});

	it('strips the rest of the set Python 3.13 reports, and only the ends', () => {
		const all =
			'\t\n\u000b\u000c\r\u001c\u001d\u001e\u001f \u0085                 　';
		expect(Array.from(all)).toHaveLength(29);
		expect(pyStrip(`${all}a b${all}`)).toBe('a b');
	});

	it('decides which profile values render the way render_profile does', () => {
		const layout = profileLayout({
			...(golden.profile as ProfileSynthesis),
			strong_profile: { a: ['\u0085', '﻿', ' v '] },
			unsure_profile: {}
		});
		// U+0085 alone is empty after strip (dropped); U+FEFF alone is a value.
		expect(layout.sections[0]!.rows[0]!.entries.map((e) => e.value)).toEqual(['﻿', 'v']);
	});

	it('splits reasoning clauses with the same set as the terminal UI', () => {
		expect(reasoningClauses('a;\u0085;b').map((c) => c.text)).toEqual(['a', 'b']);
		expect(reasoningClauses('a;﻿').map((c) => c.text)).toEqual(['a', '﻿']);
	});

	it('looksLikeUrl takes the whole value, untrimmed', () => {
		expect(looksLikeUrl('https://example.com/p?q=1#f')).toBe(true);
		expect(looksLikeUrl(' https://example.com')).toBe(false);
		expect(looksLikeUrl('https://example.com/\tx')).toBe(false);
		expect(looksLikeUrl('https://example.com/\u0085')).toBe(false);
		expect(looksLikeUrl('javascript:alert(1)')).toBe(false);
	});
});
