// Synthetic sample data for the Field Desk mock, at the scale of a real
// library: a dozen cases scanned against the full site list, several shared
// facts, a dozen calibrations. Deterministic: the same seed gives the same
// data, so screenshots and tests are stable.
//
// Every value here is made up. The shapes are the engine's (checked by the
// guards in fixtures.test.ts); the numbers agree with each other the way the
// engine's do (a case's counts add up to its sites, its record lists exactly
// its found and unresolved sites, shared facts are computed from the
// profiles with the engine's exact-match rule).

import { codePointCompare, pyStrip } from '../profile';
import { NIGHT_OWL, storyPage, storyProfile, type Story } from './sample-story';
import type {
	CalibrationRow,
	CaseSummary,
	CloudModelListing,
	CloudQuota,
	ProfileSynthesis,
	RecordAccount,
	RecordUnresolved,
	RecordView,
	ScanCounts,
	SharedFact,
	SiteExtraction,
	SiteInfo,
	Words
} from './types';

/** mulberry32: small, fast, deterministic. */
function rng(seed: number): () => number {
	let state = seed >>> 0;
	return () => {
		state = (state + 0x6d2b79f5) >>> 0;
		let t = state;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

/** The moment the sample library is "now" (fixed, so the data never moves). */
export const SAMPLE_NOW = Date.UTC(2026, 10, 20, 9, 0, 0);

const pad = (n: number) => String(n).padStart(2, '0');

/** SQLite's `CURRENT_TIMESTAMP` spelling, as results.scanned_at stores it. */
function sqliteTime(ms: number): string {
	const d = new Date(ms);
	return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())} ${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}:${pad(d.getUTCSeconds())}`;
}

/** Python's `isoformat()` with a UTC offset, as calibrated_at stores it. */
function isoTime(ms: number): string {
	return `${sqliteTime(ms).replace(' ', 'T')}+00:00`;
}

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** A calibration older than this is stale (14 days, as the engine judges it). */
export const CALIBRATION_TTL_MS = 14 * DAY;

type Plan = {
	username: string;
	daysAgo: number;
	found: number;
	inconclusive: number;
	blocked: number;
	rejected: number;
	profile: 'built' | 'none' | 'unreadable';
	/** Facts for a built profile: [field, value, confident?]. */
	facts?: [string, string, boolean][];
	/** Or the whole profile, page by page. */
	story?: Story;
};

// Shared on purpose: the email across three cases, the location and the
// avatar hash across two each, the employer once in each section.
const PLANS: Plan[] = [
	{
		username: 'night_owl',
		daysAgo: 0.2,
		found: 31,
		inconclusive: 14,
		blocked: 6,
		rejected: 2,
		profile: 'built',
		story: NIGHT_OWL
	},
	{
		username: 'kestrel.dev',
		daysAgo: 1.4,
		found: 18,
		inconclusive: 9,
		blocked: 3,
		rejected: 0,
		profile: 'built',
		facts: [
			['full_name', 'M. Quill', true],
			['email', 'm.quill@example.org', true],
			['employer', 'Lanternworks', true],
			['website', 'https://kestrel.example.org', true],
			// Different case: NOT the same value as night_owl's.
			['location', 'porto, portugal', false]
		]
	},
	{
		username: 'm4ria',
		daysAgo: 3.1,
		found: 12,
		inconclusive: 21,
		blocked: 9,
		rejected: 4,
		profile: 'built',
		facts: [
			['email', ' m.quill@example.org ', false],
			['avatar_hash', 'a91f03c2', false],
			['location', 'Lisbon', true]
		]
	},
	{ username: 'orbitfox', daysAgo: 4.6, found: 44, inconclusive: 11, blocked: 5, rejected: 1, profile: 'none' },
	{
		username: 'j_okafor',
		daysAgo: 6.0,
		found: 9,
		inconclusive: 6,
		blocked: 2,
		rejected: 0,
		profile: 'built',
		facts: [
			['full_name', 'Jide Okafor', true],
			['location', 'Lagos', true],
			['languages', 'Yoruba', false]
		]
	},
	{ username: 'sable-wren', daysAgo: 8.3, found: 3, inconclusive: 4, blocked: 1, rejected: 0, profile: 'none' },
	{ username: 'quietcartographer', daysAgo: 11.0, found: 0, inconclusive: 7, blocked: 2, rejected: 12, profile: 'none' },
	{
		username: 'tomasz.k',
		daysAgo: 13.5,
		found: 22,
		inconclusive: 10,
		blocked: 4,
		rejected: 0,
		profile: 'unreadable'
	},
	{
		username: 'lumen',
		daysAgo: 19.0,
		found: 57,
		inconclusive: 18,
		blocked: 11,
		rejected: 0,
		profile: 'built',
		facts: [
			['full_name', 'Lumen Ashby', true],
			['location', 'Lagos', false],
			['employer', 'Lanternworks', false]
		]
	},
	{
		username: 'renée_d',
		daysAgo: 26.0,
		found: 7,
		inconclusive: 5,
		blocked: 3,
		rejected: 1,
		profile: 'built',
		facts: [
			['full_name', 'Renée Duval', true],
			['location', 'Lyon', true]
		]
	},
	{ username: '0xdeadparrot', daysAgo: 34.0, found: 15, inconclusive: 25, blocked: 14, rejected: 3, profile: 'none' },
	{ username: 'harbourlight', daysAgo: 52.0, found: 26, inconclusive: 8, blocked: 2, rejected: 0, profile: 'none' }
];

const CONFIDENCES = ['Confirmed', 'Confirmed', 'Confirmed', 'Probable', 'Ambiguous'];
const TRANSPORTS = ['browser', 'browser', 'browser', 'http', 'api'];
const UNRESOLVED_REASON = new Map([
	['Unknown', 'inconclusive'],
	['WAF', 'blocked by bot protection'],
	['Illegal', 'username format rejected']
]);
const UNKNOWN_CONTEXT = ['Timeout Error', 'Connection Error', 'neither rule matched', null];

function pick<T>(items: readonly T[], next: () => number): T {
	return items[Math.floor(next() * items.length)] as T;
}

/** A shuffled copy (sorted by a random key: no index writes). */
function shuffled<T>(items: readonly T[], next: () => number): T[] {
	return items
		.map((item) => ({ key: next(), item }))
		.sort((a, b) => a.key - b.key)
		.map(({ item }) => item);
}

function profileUrl(site: SiteInfo, username: string): string {
	const home = (site.url_main ?? 'https://example.invalid').replace(/\/+$/, '');
	return `${home}/${encodeURIComponent(username)}`;
}

export type SampleLibrary = {
	cases: CaseSummary[];
	records: Map<string, RecordView>;
	extractions: Map<string, SiteExtraction[]>;
	calibrations: CalibrationRow[];
	/** How each page says each fact, where a sample tells it. */
	words: SampleWords[];
};

export type SampleWords = { username: string; site_name: string; field: string; value: string; words: Words | null };

/** The profile maps as the engine stores them: field -> list of values. */
function buildProfile(
	username: string,
	facts: [string, string, boolean][],
	accounts: { site_id: number; site_name: string; url: string }[],
	next: () => number
): ProfileSynthesis {
	const strong = new Map<string, string[]>();
	const unsure = new Map<string, string[]>();
	for (const [field, value, confident] of facts) {
		const target = confident ? strong : unsure;
		target.set(field, [...(target.get(field) ?? []), value]);
	}
	const sources = accounts.slice(0, Math.max(1, Math.min(accounts.length, 6)));
	return {
		schema_version: 8,
		username,
		input_hash: `sample-${username}`,
		mode: 'aggregate',
		resolution_status: 'aggregated',
		completeness: 'complete',
		strong_profile: Object.fromEntries(strong),
		unsure_profile: Object.fromEntries(unsure),
		provenance: facts.map(([field, value]) => ({
			field,
			value,
			source_site_ids: shuffled(sources, next)
				.slice(0, 1 + Math.floor(next() * 2))
				.map((source) => source.site_id),
			origins: ['extraction']
		})),
		source_decisions: sources.map((source) => ({
			site_id: source.site_id,
			site_name: source.site_name,
			site_url: source.url,
			disposition: 'aggregated',
			identity_status: null
		})),
		anchors: [],
		warnings: []
	};
}

/** Build the sample library over `sites` (the manifest's site list). */
export function sampleLibrary(sites: readonly SiteInfo[], seed = 7): SampleLibrary {
	const next = rng(seed);
	const usable = sites.filter((site) => !site.nsfw);
	const cases: CaseSummary[] = [];
	const records = new Map<string, RecordView>();
	const extractions = new Map<string, SiteExtraction[]>();
	let siteId = 1000;

	for (const plan of PLANS) {
		const order = shuffled(usable, next);
		const unresolvedTotal = plan.inconclusive + plan.blocked + plan.rejected;
		const foundSites = order.slice(0, plan.found);
		const unresolvedSites = order.slice(plan.found, plan.found + unresolvedTotal);
		const scannedAt = SAMPLE_NOW - plan.daysAgo * DAY;
		const lastScanned = sqliteTime(scannedAt);

		const accounts: (RecordAccount & { site_id: number })[] = foundSites.map((site, i) => ({
			site_id: (siteId += 1),
			site_name: site.name,
			url: profileUrl(site, plan.username),
			confidence: pick(CONFIDENCES, next),
			transport: pick(TRANSPORTS, next),
			scanned_at: sqliteTime(scannedAt - i * 1000)
		}));
		const statuses = [
			...Array<string>(plan.inconclusive).fill('Unknown'),
			...Array<string>(plan.blocked).fill('WAF'),
			...Array<string>(plan.rejected).fill('Illegal')
		];
		const unresolved: RecordUnresolved[] = unresolvedSites.map((site, i) => {
			const status = statuses[i] ?? 'Unknown';
			return {
				site_name: site.name,
				url: profileUrl(site, plan.username),
				status,
				reason: UNRESOLVED_REASON.get(status) ?? 'inconclusive',
				transport: status === 'Illegal' ? null : pick(TRANSPORTS, next),
				context: status === 'Unknown' ? pick(UNKNOWN_CONTEXT, next) : null
			};
		});
		const byName = (a: { site_name: string }, b: { site_name: string }) =>
			codePointCompare(a.site_name.toLowerCase(), b.site_name.toLowerCase());
		accounts.sort(byName);
		unresolved.sort(byName);

		const sitesChecked = usable.length;
		const counts: ScanCounts = {
			found: plan.found,
			absent: sitesChecked - plan.found - unresolvedTotal,
			inconclusive: plan.inconclusive,
			blocked: plan.blocked,
			rejected: plan.rejected
		};
		const httpListed = [...accounts, ...unresolved].filter((row) => row.transport === 'http').length;
		const fetchedWithoutBrowser = httpListed + Math.floor(next() * counts.absent * 0.3);

		const profile = plan.story
			? storyProfile(plan.story, plan.username, accounts)
			: plan.profile === 'built'
				? buildProfile(plan.username, plan.facts ?? [], accounts, next)
				: null;
		const updatedAt = plan.profile === 'none' ? null : sqliteTime(scannedAt + 0.3 * HOUR);
		const confident = profile
			? new Set(
					Object.entries(profile.strong_profile).flatMap(([field, values]) =>
						(Array.isArray(values) ? values : [values])
							.filter((v): v is string => typeof v === 'string')
							.map((v) => pyStrip(v))
							.filter((v) => v !== '')
							.map((v) => `${field}\u0000${v}`)
					)
				).size
			: 0;

		cases.push({
			username: plan.username,
			last_scanned_at: lastScanned,
			sites_checked: sitesChecked,
			counts,
			fetched_without_browser: fetchedWithoutBrowser,
			profile: plan.profile,
			profile_updated_at: updatedAt,
			confident_facts: confident,
			pending_analysis: null,
			person: null
		});

		records.set(plan.username, {
			record: {
				username: plan.username,
				known: true,
				last_scanned_at: lastScanned,
				sites_checked: sitesChecked,
				accounts_found: plan.found,
				accounts: accounts.map(({ site_id: _id, ...account }) => account),
				unresolved,
				extraction_models: plan.found > 0 ? [{ model: 'qwen3-8b-q4_k_m.gguf', count: Math.ceil(plan.found / 2) }] : [],
				pending_analysis: 0,
				usable_evidence: 0,
				profile_updated_at: updatedAt,
				profile,
				profile_unreadable: plan.profile === 'unreadable'
			},
			analysis_counts_known: false,
			person: null,
			corrections: { accounts: [], removed: [], levels: [] },
			facts: []
		});

		extractions.set(
			plan.username,
			accounts.map((account, i) => {
				const told = plan.story && storyPage(plan.story, account.site_name);
				const analysed = told !== undefined || i % 2 === 0;
				const facts: Record<string, string[]> | null =
					told ?? (!analysed ? null : i % 4 === 0 ? Object.fromEntries([['display_name', [plan.username]]]) : {});
				return {
					site_id: account.site_id,
					site_name: account.site_name,
					site_url: account.url,
					scanned_at: account.scanned_at,
					facts,
					fact_count: facts ? Object.values(facts).reduce((n, values) => n + values.length, 0) : 0,
					contract: 'unknown',
					model: analysed ? 'qwen3-8b-q4_k_m.gguf' : null,
					reasoning: null
				};
			})
		);
	}

	// A dozen calibrations: a mix of tiers, a third of them stale.
	const reasons: [CalibrationRow['tier'], string | null, string | null][] = [
		['http', null, null],
		['http', null, null],
		['browser', 'absent', 'the http tier decided a known account absent'],
		['browser', 'blocked', 'challenge page over plain http'],
		['unverified', 'blocked', 'challenge page on every tier'],
		['unverified', 'absent_everywhere', 'every known user read as absent'],
		['unverified', 'undecided', 'neither rule matched'],
		['unverified', 'network_error', 'Connection Error'],
		['unverified', 'unstable', 'two rounds disagreed'],
		['unverified', 'claimed_both', 'the random username also read as found']
	];
	const calibrations: CalibrationRow[] = shuffled(usable, next)
		.slice(0, 12)
		.map((site, i) => {
			const [tier, reason, detail] = reasons[i % reasons.length] ?? ['http', null, null];
			const age = i % 3 === 2 ? 15 + i * 2 : 1 + i;
			return {
				site_name: site.name,
				tier,
				reason,
				detail,
				known_user: tier === 'unverified' && reason === 'blocked' ? null : `known_${i}`,
				calibrated_at: isoTime(SAMPLE_NOW - age * DAY),
				stale: age * DAY > CALIBRATION_TTL_MS
			};
		})
		.sort((a, b) => codePointCompare(a.site_name.toLowerCase(), b.site_name.toLowerCase()));

	const words = PLANS.flatMap(({ username, story }) =>
		(story?.facts ?? []).flatMap(({ field, value, said }) =>
			said.map((source) => ({ username, site_name: source.site, field, value, words: source.words }))
		)
	);
	return { cases, records, extractions, calibrations, words };
}

/** The case list order: most recently scanned first, then by username
 * (SQLite's `ORDER BY MAX(scanned_at) DESC, username ASC`, NULL last). */
export function sortCases(cases: CaseSummary[]): CaseSummary[] {
	return [...cases].sort((a, b) => {
		if (a.last_scanned_at !== b.last_scanned_at) {
			if (a.last_scanned_at === null) return 1;
			if (b.last_scanned_at === null) return -1;
			return a.last_scanned_at < b.last_scanned_at ? 1 : -1;
		}
		return codePointCompare(a.username, b.username);
	});
}

/** `shared_facts` over stored profiles, with the engine's rule: string or
 * list-of-strings values, stripped, empties dropped, a value in both sections
 * counted once as confident, byte-equal grouping, 2+ distinct holders. */
export function computeSharedFacts(profiles: { username: string; profile: ProfileSynthesis }[]): SharedFact[] {
	const groups = new Map<string, { field: string; value: string; holders: Map<string, 'confident' | 'unsure'> }>();
	for (const { username, profile } of profiles) {
		const seen = new Set<string>();
		const sections: ['confident' | 'unsure', Record<string, unknown>][] = [
			['confident', profile.strong_profile ?? {}],
			['unsure', profile.unsure_profile ?? {}]
		];
		for (const [confidence, map] of sections) {
			for (const [field, raw] of Object.entries(map)) {
				for (const item of Array.isArray(raw) ? raw : [raw]) {
					if (typeof item !== 'string') continue;
					const value = pyStrip(item);
					const key = `${field}\u0000${value}`;
					if (value === '' || seen.has(key)) continue;
					seen.add(key);
					const group = groups.get(key) ?? { field, value, holders: new Map() };
					if (!group.holders.has(username)) group.holders.set(username, confidence);
					groups.set(key, group);
				}
			}
		}
	}
	return [...groups.values()]
		.filter((group) => group.holders.size >= 2)
		.map((group) => ({
			field: group.field,
			value: group.value,
			holders: [...group.holders.entries()]
				.sort(([a], [b]) => codePointCompare(a, b))
				.map(([username, confidence]) => ({ username, confidence }))
		}))
		.sort(
			(a, b) =>
				b.holders.length - a.holders.length ||
				codePointCompare(a.field, b.field) ||
				codePointCompare(a.value, b.value)
		);
}

// ------------------------------------------------------- hosted providers

/** The engine's rule: on OpenRouter only a `:free` id is free; elsewhere
 * both stated prices zero. Never with a non-zero price. */
const listing = (
	id: string,
	display_name: string,
	context_length: number | null,
	prices: [number, number] | null,
	structured_output: boolean | null,
	provider = 'openrouter'
): CloudModelListing => ({
	id,
	display_name,
	context_length,
	free:
		(prices === null || (prices[0] === 0 && prices[1] === 0)) &&
		(provider === 'openrouter' ? id.endsWith(':free') : prices !== null),
	prompt_price_per_million: prices ? prices[0] : null,
	completion_price_per_million: prices ? prices[1] : null,
	structured_output
});

/** What `list_cloud_models` answers per provider in the mock. OpenRouter
 * mixes free and paid models with prices; Gemini and Groq state no price
 * (so nothing there is "free"); OpenAI's listing fails, to show the error
 * path. Made-up data in the providers' real shapes. */
export const SAMPLE_CLOUD_MODELS: Readonly<Record<string, readonly CloudModelListing[] | 'unreachable'>> = {
	openrouter: [
		listing('meta-llama/llama-3.3-70b-instruct:free', 'Meta: Llama 3.3 70B Instruct (free)', 65536, [0, 0], true),
		listing('google/gemma-3-27b-it:free', 'Google: Gemma 3 27B (free)', 96000, [0, 0], true),
		listing('qwen/qwen3-235b-a22b:free', 'Qwen: Qwen3 235B A22B (free)', 40960, [0, 0], false),
		listing('mistralai/mistral-small-3.2-24b-instruct:free', 'Mistral: Mistral Small 3.2 24B (free)', 96000, [0, 0], true),
		listing('deepseek/deepseek-r1:free', 'DeepSeek: R1 (free)', 163840, [0, 0], false),
		listing('openai/gpt-4o-mini', 'OpenAI: GPT-4o-mini', 128000, [0.15, 0.6], true),
		listing('google/gemini-2.5-flash', 'Google: Gemini 2.5 Flash', 1048576, [0.3, 2.5], true),
		listing('anthropic/claude-sonnet-4.5', 'Anthropic: Claude Sonnet 4.5', 1000000, [3, 15], true),
		listing('meta-llama/llama-3.3-70b-instruct', 'Meta: Llama 3.3 70B Instruct', 131072, [0.13, 0.39], true)
	],
	gemini: [
		listing('gemini-2.5-flash', 'Gemini 2.5 Flash', null, null, null, 'other'),
		listing('gemini-2.5-flash-lite', 'Gemini 2.5 Flash-Lite', null, null, null, 'other'),
		listing('gemini-2.5-pro', 'Gemini 2.5 Pro', null, null, null, 'other')
	],
	groq: [
		listing('llama-3.3-70b-versatile', 'llama-3.3-70b-versatile', 131072, null, null, 'other'),
		listing('llama-3.1-8b-instant', 'llama-3.1-8b-instant', 131072, null, null, 'other'),
		listing('openai/gpt-oss-20b', 'openai/gpt-oss-20b', 131072, null, null, 'other')
	],
	openai: 'unreachable'
};

/** The mock's `cloud_quota` for an OpenRouter `:free` model: 37 of 50 left,
 * resetting at the next 00:00 UTC after `now`. */
export function sampleQuota(now: number): CloudQuota {
	const next = new Date(now);
	next.setUTCHours(24, 0, 0, 0);
	return { kind: 'daily_free', used: 13, limit: 50, remaining: 37, resets_at: next.toISOString().replace('.000Z', 'Z') };
}
