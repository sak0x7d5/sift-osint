// Runtime type guards for what the Rust commands return.
//
// Each guard is built against its TypeScript type (`obj<T>` demands a guard for
// every key of T, typed to that key), and checks EXACT keys: a field the Rust
// side adds, drops or renames fails the guard. `fixtures.test.ts` runs every
// fixture the Rust test wrote through these, so the two sides cannot drift
// apart silently. The window also uses them on fixture data in the mock.

import type {
	AppError,
	AppStatus,
	CalibrationRow,
	CaseSummary,
	CorrectionsView,
	FactSource,
	LevelFact,
	Words,
	DeleteResult,
	LinkSuggestion,
	LinkedUsername,
	PersonSummary,
	PersonView,
	ProfileSynthesis,
	RecordAccount,
	RecordUnresolved,
	RecordView,
	ScanCounts,
	SettingsValues,
	SettingsView,
	SharedFact,
	SiteExtraction,
	SiteInfo,
	UsernameListing,
	UsernameRecord
} from './types';

/** Appends a problem per mismatch, naming where (`$.record.accounts[0].url`). */
export type Guard<T> = {
	(value: unknown, path: string, problems: string[]): void;
	/** Type-level only: ties the guard to T. Never set. */
	readonly __type?: T;
	/** The key may be absent (an optional field). */
	readonly optional?: true;
};

function guard<T>(check: (value: unknown, path: string, problems: string[]) => void): Guard<T> {
	return check as Guard<T>;
}

const describe = (value: unknown): string =>
	value === null ? 'null' : Array.isArray(value) ? 'array' : typeof value;

export const str: Guard<string> = guard((v, path, out) => {
	if (typeof v !== 'string') out.push(`${path}: expected string, got ${describe(v)}`);
});

export const num: Guard<number> = guard((v, path, out) => {
	if (typeof v !== 'number' || !Number.isFinite(v)) out.push(`${path}: expected number, got ${describe(v)}`);
});

export const bool: Guard<boolean> = guard((v, path, out) => {
	if (typeof v !== 'boolean') out.push(`${path}: expected boolean, got ${describe(v)}`);
});

export const unknownValue: Guard<unknown> = guard(() => undefined);

export function lit<const L extends readonly (string | boolean | number)[]>(...values: L): Guard<L[number]> {
	return guard((v, path, out) => {
		if (!values.includes(v as L[number])) out.push(`${path}: expected one of ${JSON.stringify(values)}, got ${JSON.stringify(v)}`);
	});
}

export function nullable<T>(inner: Guard<T>): Guard<T | null> {
	return guard((v, path, out) => {
		if (v !== null) inner(v, path, out);
	});
}

/** A key that may be absent; when present it must match `inner` (never null). */
export function optional<T>(inner: Guard<T>): Guard<T | undefined> {
	const check = guard<T | undefined>((v, path, out) => {
		if (v !== undefined) inner(v, path, out);
	});
	return Object.assign(check, { optional: true as const });
}

export function arr<T>(inner: Guard<T>): Guard<T[]> {
	return guard((v, path, out) => {
		if (!Array.isArray(v)) {
			out.push(`${path}: expected array, got ${describe(v)}`);
			return;
		}
		v.forEach((item, i) => inner(item, `${path}[${i}]`, out));
	});
}

export function dict<T>(inner: Guard<T>): Guard<Record<string, T>> {
	return guard((v, path, out) => {
		if (typeof v !== 'object' || v === null || Array.isArray(v)) {
			out.push(`${path}: expected object, got ${describe(v)}`);
			return;
		}
		for (const [key, item] of Object.entries(v)) inner(item, `${path}.${key}`, out);
	});
}

type Shape<T> = { [K in keyof T]-?: Guard<T[K]> };

/** An object with exactly these keys (optional ones may be missing). */
export function obj<T>(shape: Shape<T>): Guard<T> {
	const entries = Object.entries(shape) as [string, Guard<unknown>][];
	return guard((v, path, out) => {
		if (typeof v !== 'object' || v === null || Array.isArray(v)) {
			out.push(`${path}: expected object, got ${describe(v)}`);
			return;
		}
		const record = v as Record<string, unknown>;
		for (const [key, check] of entries) {
			if (!(key in record)) {
				if (!check.optional) out.push(`${path}.${key}: missing`);
				continue;
			}
			check(record[key], `${path}.${key}`, out);
		}
		for (const key of Object.keys(record)) {
			if (!(key in shape)) out.push(`${path}.${key}: not in the TypeScript type`);
		}
	});
}

/** Problems with `value` as a T; empty means it matches. */
export function problems<T>(check: Guard<T>, value: unknown): string[] {
	const out: string[] = [];
	check(value, '$', out);
	return out;
}

export function matches<T>(check: Guard<T>, value: unknown): value is T {
	return problems(check, value).length === 0;
}

// ------------------------------------------------------------------ types

export const appErrorGuard: Guard<AppError> = obj<AppError>({
	code: str as Guard<AppError['code']>,
	message: str,
	detail: optional(str)
});

export const appStatusGuard: Guard<AppStatus> = obj<AppStatus>({
	app_version: str,
	capabilities: obj<AppStatus['capabilities']>({ scan: bool, ai: bool, calibration: bool, updater: bool }),
	paths: obj<AppStatus['paths']>({ database: str, config: str, browser_cache: optional(str) }),
	first_run: bool,
	legacy_data_found: bool,
	config: obj<AppStatus['config']>({
		state: lit('ok', 'missing', 'unreadable', 'newer_version'),
		message: optional(str)
	}),
	database: obj<AppStatus['database']>({ state: lit('ok', 'missing', 'unavailable'), message: optional(str) }),
	manifest: obj<AppStatus['manifest']>({ state: lit('ok', 'failed'), site_count: num, message: optional(str) }),
	browser: optional(
		obj<NonNullable<AppStatus['browser']>>({
			state: lit('installed', 'not_installed', 'override', 'override_missing', 'unsupported'),
			version: optional(str),
			path: optional(str)
		})
	),
	ai: obj<AppStatus['ai']>({
		configured: bool,
		provider: optional(str),
		model: optional(str),
		base_url: optional(str),
		base_url_from_env: bool,
		is_cloud: bool
	}),
	active_job: optional(
		nullable(
			obj<NonNullable<AppStatus['active_job']>>({
				job_id: str,
				kind: lit('scan', 'profile', 'calibration', 'browser_install', 'model_setup', 'update'),
				username: nullable(str),
				person: bool,
				started_at: str
			})
		)
	)
});

export const usernameListingGuard: Guard<UsernameListing> = obj<UsernameListing>({
	username: str,
	total_sites: num,
	claimed_sites: num,
	last_scanned_at: nullable(str),
	has_profile: bool
});

const accountGuard = obj<RecordAccount>({
	site_name: str,
	url: str,
	confidence: nullable(str),
	transport: nullable(str),
	scanned_at: nullable(str),
	username: optional(str)
});

const unresolvedGuard = obj<RecordUnresolved>({
	site_name: str,
	url: str,
	status: str,
	reason: str,
	transport: nullable(str),
	context: nullable(str),
	username: optional(str)
});

type Anchor = ProfileSynthesis['anchors'][number];

export const profileGuard: Guard<ProfileSynthesis> = obj<ProfileSynthesis>({
	schema_version: num,
	username: str,
	input_hash: str,
	mode: lit('aggregate', 'anchored'),
	resolution_status: str,
	completeness: str,
	strong_profile: dict(unknownValue),
	unsure_profile: dict(unknownValue),
	provenance: arr(
		obj<ProfileSynthesis['provenance'][number]>({
			field: str,
			value: str,
			source_site_ids: arr(num),
			origins: arr(str)
		})
	),
	source_decisions: arr(
		obj<ProfileSynthesis['source_decisions'][number]>({
			site_id: num,
			site_name: str,
			site_url: nullable(str),
			disposition: str,
			identity_status: nullable(str),
			username: optional(str)
		})
	),
	anchors: arr(
		obj<Anchor>({ field: str, value: str, trust: lit('verified', 'strong', 'context'), source: nullable(str) })
	),
	warnings: arr(str),
	person: optional(str),
	usernames: optional(arr(str))
});

type KnownRecord = Extract<UsernameRecord, { known: true }>;

const knownRecordGuard = obj<KnownRecord>({
	username: str,
	known: lit(true),
	last_scanned_at: nullable(str),
	sites_checked: num,
	accounts_found: num,
	accounts: arr(accountGuard),
	unresolved: arr(unresolvedGuard),
	extraction_models: arr(obj<KnownRecord['extraction_models'][number]>({ model: nullable(str), count: num })),
	pending_analysis: num,
	usable_evidence: num,
	profile_updated_at: nullable(str),
	profile: nullable(profileGuard),
	profile_unreadable: bool
});

const unknownRecordGuard = obj<Extract<UsernameRecord, { known: false }>>({ username: str, known: lit(false) });

export const usernameRecordGuard: Guard<UsernameRecord> = guard((v, path, out) => {
	const known = typeof v === 'object' && v !== null && (v as { known?: unknown }).known;
	(known === true ? knownRecordGuard : unknownRecordGuard)(v, path, out);
});

const correctionsGuard = obj<CorrectionsView>({
	accounts: arr(
		obj<CorrectionsView['accounts'][number]>({
			site_name: str,
			state: lit('theirs', 'unsure', 'not_them'),
			automatic: nullable(lit('confident', 'unsure', 'excluded')),
			username: optional(str)
		})
	),
	removed: arr(obj<CorrectionsView['removed'][number]>({ field: str, value: str, usernames: optional(arr(str)) })),
	levels: arr(
		obj<CorrectionsView['levels'][number]>({ field: str, value: str, level: lit('strong', 'weak'), usernames: optional(arr(str)) })
	)
});

const levelFactGuard = obj<LevelFact>({
	field: str,
	value: str,
	level: lit('strong', 'weak', 'hidden'),
	automatic: lit('strong', 'weak', 'hidden'),
	reason: lit('agree', 'about', 'once', 'unchecked', 'unsure', 'no_source', 'not_them'),
	said: nullable(lit('strong', 'weak', 'wrong')),
	sources: arr(
		obj<FactSource>({
			site_name: str,
			username: optional(str),
			words: nullable(obj<Words>({ place: lit('about', 'text', 'reworded'), label: nullable(str), before: str, said: str, after: str }))
		})
	)
});

export const recordViewGuard: Guard<RecordView> = obj<RecordView>({
	record: usernameRecordGuard,
	analysis_counts_known: bool,
	person: nullable(str),
	corrections: correctionsGuard,
	facts: arr(levelFactGuard)
});

export const siteExtractionGuard: Guard<SiteExtraction> = obj<SiteExtraction>({
	site_id: num,
	site_name: str,
	site_url: nullable(str),
	scanned_at: nullable(str),
	facts: nullable(dict(arr(str))),
	fact_count: num,
	contract: lit('current', 'superseded', 'unknown'),
	model: nullable(str),
	reasoning: nullable(str),
	username: optional(str)
});

// ------------------------------------------------------ Field Desk reads

const scanCountsGuard = obj<ScanCounts>({ found: num, absent: num, inconclusive: num, blocked: num, rejected: num });

export const caseSummaryGuard: Guard<CaseSummary> = obj<CaseSummary>({
	username: str,
	last_scanned_at: nullable(str),
	sites_checked: num,
	counts: scanCountsGuard,
	fetched_without_browser: num,
	profile: lit('built', 'none', 'unreadable'),
	profile_updated_at: nullable(str),
	confident_facts: num,
	pending_analysis: nullable(num),
	person: nullable(str)
});

// ---------------------------------------------------------------- People

export const personSummaryGuard: Guard<PersonSummary> = obj<PersonSummary>({
	name: str,
	usernames: arr(str),
	sites_checked: num,
	accounts_found: num,
	last_scanned_at: nullable(str),
	profile: lit('built', 'none', 'unreadable'),
	profile_updated_at: nullable(str),
	confident_facts: num
});

export const personViewGuard: Guard<PersonView> = obj<PersonView>({
	name: str,
	usernames: arr(
		obj<LinkedUsername>({
			username: str,
			sites_checked: num,
			accounts_found: num,
			last_scanned_at: nullable(str)
		})
	),
	record: usernameRecordGuard,
	profile_outdated: bool,
	analysis_counts_known: bool,
	corrections: correctionsGuard,
	facts: arr(levelFactGuard)
});

export const linkSuggestionGuard: Guard<LinkSuggestion> = obj<LinkSuggestion>({
	first: str,
	second: str,
	first_person: nullable(str),
	second_person: nullable(str),
	reasons: arr(obj<LinkSuggestion['reasons'][number]>({ username: str, site_name: str, text: str }))
});

export const siteInfoGuard: Guard<SiteInfo> = obj<SiteInfo>({
	name: str,
	category: nullable(str),
	url_main: nullable(str),
	nsfw: bool
});

export const sharedFactGuard: Guard<SharedFact> = obj<SharedFact>({
	field: str,
	value: str,
	holders: arr(
		obj<SharedFact['holders'][number]>({ username: str, confidence: lit('confident', 'unsure') })
	)
});

export const calibrationRowGuard: Guard<CalibrationRow> = obj<CalibrationRow>({
	site_name: str,
	tier: lit('http', 'browser', 'unverified'),
	reason: nullable(str),
	detail: nullable(str),
	known_user: nullable(str),
	calibrated_at: nullable(str),
	stale: bool
});

const aiValuesGuard = obj<NonNullable<SettingsValues['ai']>>({
	provider: str,
	base_url: str,
	model: str,
	models_dir: nullable(str),
	server_binary: nullable(str),
	temperature: num,
	context_length: num,
	api_key_env: nullable(str),
	requests_per_minute: nullable(num)
});

const settingsValuesGuard = obj<SettingsValues>({
	ai: nullable(aiValuesGuard),
	scan: obj<SettingsValues['scan']>({
		transport: lit('auto', 'browser', 'http'),
		concurrency: num,
		timeout: num,
		proxy: nullable(str),
		nsfw: bool
	}),
	output: obj<SettingsValues['output']>({
		color: bool,
		verbose: bool,
		theme: str,
		density: lit('comfortable', 'compact')
	}),
	update: obj<SettingsValues['update']>({ check_on_startup: bool })
});

export const deleteResultGuard: Guard<DeleteResult> = obj<DeleteResult>({ deleted_results: num });

export const settingsViewGuard: Guard<SettingsView> = obj<SettingsView>({
	path: str,
	state: lit('ok', 'missing', 'unreadable', 'newer_version'),
	values: settingsValuesGuard,
	defaults: settingsValuesGuard,
	choices: obj<SettingsView['choices']>({
		transport: arr(str),
		theme: arr(str),
		concurrency: arr(num),
		timeout: arr(num),
		context_length: arr(num)
	}),
	env_overrides: obj<SettingsView['env_overrides']>({ base_url: optional(str) })
});
