// Answers for every command, used when the window is NOT inside Tauri
// (`npm run dev` in a normal browser, and the unit tests), and inside Tauri for
// any command the Rust side does not implement yet.
//
// The Library reads and `app_status` are served from `fixtures/*.json`: the
// exact JSON the Rust commands return for the test database
// (tests/golden/sample.sqlite), written by src-tauri/tests/fixtures.rs and
// checked against the TypeScript types by fixtures.test.ts. So what the mock
// shows is what the engine sends, not a hand-made imitation of it.
//
// The Field Desk reads add a synthetic library at real scale on top
// (`sample-data.ts`): a dozen more cases scanned against the real site list
// (`list_sites` is the bundled manifest's fixture), their records, the facts
// they share and a dozen calibrations. The fixture cases stay as they are.
//
// Rules: no network, no storage beyond this module's memory. Commands whose
// engine part does not exist reject with `not_available_yet`, as the real
// engine does -- so the UI's "arrives in a later version" paths are exercised
// here too.

import type {
	AccountState,
	AppError,
	AppStatus,
	CalibrationRow,
	CaseSummary,
	DeleteResult,
	ExportFormat,
	FactLevel,
	LicenseNotice,
	PersonView,
	ProfileSynthesis,
	RecordView,
	SettingsPatch,
	SettingsValues,
	SettingsView,
	SharedFact,
	SiteExtraction,
	SiteInfo,
	UsernameListing,
	Words
} from './types';
import {
	appStatusGuard,
	arr,
	calibrationRowGuard,
	caseSummaryGuard,
	problems,
	recordViewGuard,
	siteExtractionGuard,
	siteInfoGuard,
	usernameListingGuard,
	type Guard
} from './guards';
import { codePointCompare } from '../profile';
import {
	CALIBRATION_TTL_MS,
	SAMPLE_CLOUD_MODELS,
	SAMPLE_NOW,
	computeSharedFacts,
	sampleLibrary,
	sampleQuota,
	sortCases
} from './sample-data';
import { factKey } from '../corrections';
import { SampleCorrections } from './sample-corrections';
import { SamplePeople } from './sample-people';
import { cloudProvider } from '../ai/providers';

/** Every fixture file, by name (`record.golden_user.json`, ...). */
export const FIXTURES: Record<string, unknown> = Object.fromEntries(
	Object.entries(import.meta.glob('./fixtures/*.json', { eager: true, import: 'default' })).map(([path, value]) => [
		path.slice(path.lastIndexOf('/') + 1),
		value
	])
);

/** A fixture, checked against its type: a mismatch is a loud failure here
 * rather than a screen quietly drawing something the engine never sends. */
function fixture<T>(name: string, check: Guard<T>): T {
	const value = FIXTURES[name];
	const found = problems(check, value);
	if (value === undefined || found.length > 0) {
		throw new Error(`fixture ${name} does not match its type: ${found.join('; ')}`);
	}
	return value as T;
}

function fixturesStartingWith<T>(prefix: string, check: Guard<T>): T[] {
	return Object.keys(FIXTURES)
		.filter((name) => name.startsWith(prefix))
		.sort()
		.map((name) => fixture(name, check));
}

const STATUS_FIXTURE = fixture('app_status.json', appStatusGuard);

/** The fixture's machine paths are placeholders; show what they stand for. */
export const MOCK_APP_STATUS: AppStatus = {
	...STATUS_FIXTURE,
	// The fixture is the desktop app's answer; a plain browser cannot scan.
	capabilities: { ...STATUS_FIXTURE.capabilities, scan: false, calibration: false },
	paths: {
		...STATUS_FIXTURE.paths,
		database: 'sample.sqlite (the test database)',
		config: 'config.toml (sample: not present)',
		browser_cache: '.cloakbrowser (sample: empty)'
	},
	...(STATUS_FIXTURE.browser
		? { browser: { ...STATUS_FIXTURE.browser, path: STATUS_FIXTURE.browser.path?.replace('<BROWSER_CACHE>', '.cloakbrowser') } }
		: {})
};

const LISTINGS: UsernameListing[] = fixture('list_usernames.json', arr(usernameListingGuard));

const RECORDS: RecordView[] = fixturesStartingWith('record.', recordViewGuard);

/** Extractions fixtures, keyed by the username of the record fixture with the
 * same label (`extractions.golden_user.json` belongs to `record.golden_user.json`). */
const EXTRACTIONS = new Map<string, SiteExtraction[]>(
	Object.keys(FIXTURES)
		.filter((name) => name.startsWith('record.'))
		.map((name) => {
			const label = name.slice('record.'.length);
			const view = fixture(name, recordViewGuard);
			return [view.record.username, fixture(`extractions.${label}`, arr(siteExtractionGuard))];
		})
);

const SITES: SiteInfo[] = fixture('list_sites.json', arr(siteInfoGuard));

/** The synthetic cases, records and calibrations over the real site list. */
const SAMPLE = sampleLibrary(SITES);

/** The fixture cases first in their own right, then the synthetic ones, in
 * the engine's order. */
const CASES: CaseSummary[] = sortCases([
	...fixture('list_cases.json', arr(caseSummaryGuard)),
	...SAMPLE.cases
]);

/** The real sample calibrations plus the synthetic dozen, by site name. The
 * fixture rows were judged at the fixture's own clock; here they are judged
 * at the sample library's, as the engine would judge them today. */
const CALIBRATIONS: CalibrationRow[] = [
	...fixture('get_calibrations.json', arr(calibrationRowGuard)).map((row) => {
		const at = row.calibrated_at === null ? Number.NaN : Date.parse(row.calibrated_at);
		const age = SAMPLE_NOW - at;
		return { ...row, stale: !(age >= 0 && age <= CALIBRATION_TTL_MS) };
	}),
	...SAMPLE.calibrations
].sort((a, b) => codePointCompare(a.site_name.toLowerCase(), b.site_name.toLowerCase()));

/** Computed from every profile the mock holds, fixture and synthetic alike. */
const SHARED_FACTS: SharedFact[] = computeSharedFacts(
	[...RECORDS, ...SAMPLE.records.values()].flatMap((view) =>
		view.record.known && view.record.profile
			? [{ username: view.record.username, profile: view.record.profile as ProfileSynthesis }]
			: []
	)
);

/** Usernames deleted in this page's lifetime (the mock's only write to the
 * library; a reload brings them back). */
const deleted = new Set<string>();

function recordView(username: string): RecordView {
	const stored = deleted.has(username)
		? undefined
		: (RECORDS.find((view) => view.record.username === username) ?? SAMPLE.records.get(username));
	return stored
		? structuredClone(stored)
		: {
				record: { username, known: false },
				analysis_counts_known: false,
				person: null,
				corrections: { accounts: [], removed: [], levels: [] },
				facts: []
			};
}

const extractionsOf = (username: string): SiteExtraction[] =>
	structuredClone(EXTRACTIONS.get(username) ?? SAMPLE.extractions.get(username) ?? []);

const PEOPLE = new SamplePeople(
	{ record: recordView, extractions: extractionsOf, cases: () => CASES.filter((row) => !deleted.has(row.username)) },
	[
		{ name: 'Mara Quill', usernames: ['night_owl', 'kestrel.dev'], built: true },
		{ name: 'Harbour contact', usernames: ['harbourlight', 'sable-wren'], built: false }
	]
);

const wordsKey = (...parts: string[]) => parts.join('\u0000');
/** How each page says each fact, taken from the records that quote it. */
const WORDS = new Map<string, Words | null>(
	[
		...SAMPLE.words,
		...RECORDS.flatMap(({ record: { username }, facts }) =>
			facts.flatMap(({ field, value, sources }) => sources.map(({ site_name, words }) => ({ username, field, value, site_name, words })))
		)
	].map((said) => [wordsKey(said.username, said.site_name, said.field, factKey(said.value)), said.words])
);

const CORRECTIONS = new SampleCorrections(
	extractionsOf,
	(username, site, field, value) => WORDS.get(wordsKey(username, site, field, factKey(value))) ?? null
);

/** The record or person as stored, with the user's corrections laid over it. */
function corrected<T extends RecordView | PersonView>(view: T, usernames: readonly string[], person: boolean): T {
	const { record } = view;
	if (!record.known) return view;
	return {
		...view,
		record: { ...record, profile: CORRECTIONS.layOver(usernames, person, record.profile) },
		corrections: CORRECTIONS.view(usernames, person, record.profile),
		facts: CORRECTIONS.facts(usernames, person, record.profile)
	};
}

const DEFAULTS: SettingsValues = {
	ai: {
		provider: 'llamacpp',
		base_url: 'http://127.0.0.1:8080',
		model: '',
		models_dir: null,
		server_binary: null,
		temperature: 0.1,
		context_length: 8192,
		api_key_env: null,
		requests_per_minute: null
	},
	scan: { transport: 'auto', concurrency: 30, timeout: 60, proxy: null, nsfw: false },
	output: { color: true, verbose: false, theme: 'sift', density: 'comfortable' },
	update: { check_on_startup: false }
};

let storedValues: SettingsValues = structuredClone({ ...DEFAULTS, ai: null });

function settingsView(): SettingsView {
	return {
		path: MOCK_APP_STATUS.paths.config,
		state: 'ok',
		values: structuredClone(storedValues),
		defaults: structuredClone(DEFAULTS),
		choices: {
			transport: ['auto', 'browser', 'http'],
			theme: [
				'sift',
				'amoled',
				'amoled-violet',
				'amoled-mono',
				'nord',
				'tokyo-night',
				'dracula',
				'catppuccin-mocha',
				'gruvbox',
				'solarized-light'
			],
			concurrency: [1, 5, 10, 20, 30, 50, 75, 100],
			timeout: [10, 15, 30, 45, 60, 90, 120],
			context_length: [2048, 4096, 8192, 16384, 32768, 65536, 131072]
		},
		env_overrides: {}
	};
}

function applyPatch(patch: SettingsPatch): void {
	let next = structuredClone(storedValues) as unknown as Record<string, Record<string, unknown> | null>;
	const defaults = DEFAULTS as unknown as Record<string, Record<string, unknown>>;
	for (const [key, value] of Object.entries(patch)) {
		const [section, name, ...rest] = key.split('.');
		if (!section || !name || rest.length > 0 || !(section in defaults) || !(name in (defaults[section] ?? {}))) {
			throw notAvailable('invalid_input', `Unknown setting: ${key}`);
		}
		// Fresh objects with computed keys, not `obj[key] = v`: the safety lint
		// refuses computed-key writes (they are how a sink name hides).
		const target = next[section] ?? structuredClone(defaults[section] ?? {});
		next = { ...next, [section]: { ...target, [name]: value === null ? defaults[section]?.[name] : value } };
	}
	storedValues = next as unknown as SettingsValues;
}

/** Test hook: put the in-memory settings back to their initial state. */
export function resetMockSettings(): void {
	storedValues = structuredClone({ ...DEFAULTS, ai: null });
}

/** Hosted providers with a "stored" key (a yes/no, never a key) and the
 * consent grants (`provider base_url`), for this page's lifetime. Four
 * providers start with a sample "stored" key so the model picker has
 * something to list in a plain browser; Anthropic starts without one. */
const SAMPLE_KEYS = ['openrouter', 'gemini', 'groq', 'openai'] as const;
const mockKeys = new Set<string>(SAMPLE_KEYS);
const mockConsent = new Set<string>();

/** Test hook: the sample keys back, no consent on file. */
export function resetMockCloud(): void {
	mockKeys.clear();
	for (const id of SAMPLE_KEYS) mockKeys.add(id);
	mockConsent.clear();
}

const trimUrl = (url: unknown) => String(url ?? '').trim().replace(/\/+$/, '');

/** As the engine: a stored key goes only to the provider's own address or
 * to an endpoint already agreed to. */
function listCloudModels(provider: string, baseUrl: string): unknown {
	const preset = cloudProvider(provider);
	if (!preset) throw notAvailable('invalid_input', 'provider: not a hosted provider');
	if (!/^https?:\/\/[^\s/]+/i.test(baseUrl)) throw notAvailable('invalid_input', 'base_url: an http or https address');
	const hasKey = mockKeys.has(provider);
	if (!hasKey && preset.keyRequired) {
		throw notAvailable('ai_key_missing', `No API key for ${preset.label}. Save one in AI settings.`);
	}
	const own = preset.defaultBaseUrl !== null && trimUrl(preset.defaultBaseUrl) === baseUrl;
	if (hasKey && !own && !mockConsent.has(`${provider} ${baseUrl}`)) {
		throw notAvailable(
			'ai_consent_required',
			'The model list loads from this address after you agree to use it.'
		);
	}
	const sample = SAMPLE_CLOUD_MODELS[provider];
	if (sample === undefined || sample === 'unreachable') {
		throw notAvailable('ai_endpoint_unreachable', `Unable to reach ${preset.label} at ${baseUrl}.`);
	}
	return structuredClone(sample);
}

/** As the engine: only an OpenRouter model has an answer, and the free
 * count is asked only of the provider's own address or an agreed endpoint,
 * with a stored key. */
function cloudQuota(): unknown {
	const ai = storedValues.ai;
	if (!ai || ai.provider !== 'openrouter') return { kind: 'unknown' };
	if (!ai.model.trim().endsWith(':free')) return { kind: 'paid' };
	const baseUrl = trimUrl(ai.base_url);
	const own = trimUrl(cloudProvider('openrouter')?.defaultBaseUrl) === baseUrl;
	if (!own && !mockConsent.has(`openrouter ${baseUrl}`)) {
		return { kind: 'unknown', reason: 'this endpoint has not been agreed to' };
	}
	if (!mockKeys.has('openrouter')) return { kind: 'unknown', reason: 'No API key for OpenRouter.' };
	return sampleQuota(Date.now());
}

function personView(name: string): PersonView {
	const view = PEOPLE.view(name);
	return corrected(view, view.usernames.map((linked) => linked.username), true);
}

/** Test hook: bring back every username deleted in this page's lifetime, and
 * the people as they started. */
export function resetMockLibrary(): void {
	deleted.clear();
	PEOPLE.reset();
	CORRECTIONS.reset();
}

function deleteUsername(username: string): DeleteResult {
	const view = recordView(username);
	if (!view.record.known) {
		throw notAvailable('not_found', 'Nothing is stored for this username.', username);
	}
	deleted.add(username);
	PEOPLE.forget(username);
	CORRECTIONS.forget(username);
	return { deleted_results: view.record.sites_checked };
}

function notAvailable(code: AppError['code'], message: string, detail?: string): AppError {
	return detail === undefined ? { code, message } : { code, message, detail };
}

const LATER = (what: string): AppError =>
	notAvailable('not_available_yet', `${what} arrives in a later version.`, 'The engine part behind this command is not ported yet.');

const NOTICE: LicenseNotice = {
	notice_id: 'mock-notice',
	version: '146.0.7680.177.5',
	platform: 'windows-x64',
	download_url: 'https://example.invalid/cloakbrowser.zip',
	license_url: 'https://example.invalid/license',
	summary: 'Mock licence summary. The real text comes from sift-browser (LICENSE_SUMMARY).',
	size_bytes: 562_000_000
};

/** Answer one command from fixtures. Throws an AppError to reject. */
export async function mockInvoke(cmd: string, args: Record<string, unknown> = {}): Promise<unknown> {
	switch (cmd) {
		case 'app_status':
			return structuredClone(MOCK_APP_STATUS);
		case 'open_external': {
			const url = String(args.url ?? '');
			if (!/^https?:\/\//i.test(url)) {
				throw notAvailable('invalid_input', 'Only http and https links can be opened.', url.slice(0, 200));
			}
			throw LATER('Opening links in your browser');
		}
		case 'reveal_path':
			throw LATER('Showing files in Explorer');
		case 'list_usernames':
			return structuredClone(LISTINGS.filter((row) => !deleted.has(row.username)));
		case 'get_record':
			return {
				...corrected(recordView(String(args.username ?? '')), [String(args.username ?? '')], false),
				person: PEOPLE.personOf(String(args.username ?? ''))
			};
		case 'get_extractions':
			return extractionsOf(String(args.username ?? ''));
		case 'list_people':
			return PEOPLE.list();
		case 'get_person':
			return personView(String(args.name ?? ''));
		case 'get_person_extractions':
			return PEOPLE.extractions(String(args.name ?? ''));
		case 'suggest_links':
			return PEOPLE.suggestions();
		case 'create_person':
			return PEOPLE.create(String(args.name ?? ''), (args.usernames ?? []) as string[]);
		case 'rename_person':
			return PEOPLE.rename(String(args.name ?? ''), String(args.new_name ?? ''));
		case 'delete_person':
			return PEOPLE.remove(String(args.name ?? ''));
		case 'link_usernames':
			PEOPLE.link(String(args.name ?? ''), (args.usernames ?? []) as string[]);
			return null;
		case 'unlink_username':
			PEOPLE.unlink(String(args.name ?? ''), String(args.username ?? ''));
			return null;
		case 'set_account_state':
			CORRECTIONS.mark(String(args.username ?? ''), String(args.site_name ?? ''), (args.state ?? null) as AccountState | null);
			return null;
		case 'set_fact_level':
			CORRECTIONS.setLevel(args.usernames as string[], String(args.field), String(args.value), args.level as FactLevel | null);
			return null;
		case 'remove_fact':
			CORRECTIONS.remove((args.usernames ?? []) as string[], String(args.field ?? ''), String(args.value ?? ''));
			return null;
		case 'restore_fact':
			CORRECTIONS.restore((args.usernames ?? []) as string[], String(args.field ?? ''), String(args.value ?? ''));
			return null;
		case 'list_cases':
			return structuredClone(CASES.filter((row) => !deleted.has(row.username))).map((row) => ({
				...row,
				person: PEOPLE.personOf(row.username)
			}));
		case 'list_sites':
			return structuredClone(SITES);
		case 'shared_facts':
			return structuredClone(SHARED_FACTS);
		case 'get_calibrations':
			return structuredClone(CALIBRATIONS);
		case 'delete_username':
			return deleteUsername(String(args.username ?? ''));
		case 'export_record': {
			if (!recordView(String(args.username ?? '')).record.known) {
				throw notAvailable('not_found', 'Nothing is stored for this username.');
			}
			// A plain browser has no Save dialog and no disk: say so honestly.
			throw notAvailable('not_available_yet', 'Saving a file needs the desktop app.');
		}
		case 'get_settings':
			return settingsView();
		case 'save_settings':
			applyPatch((args.patch ?? {}) as SettingsPatch);
			return settingsView();
		case 'browser_license_notice':
			return { ...NOTICE };
		case 'install_browser':
			// A plain browser has no engine and no disk: nothing can download.
			throw notAvailable('not_available_yet', 'Downloading the browser needs the desktop app.', 'A plain browser has no engine and no disk.');
		case 'remove_browser':
			throw notAvailable('not_available_yet', 'Removing the browser needs the desktop app.');
		case 'cancel_job':
			return null;
		case 'attach_job':
			throw notAvailable('not_found', 'No such job.');
		case 'plan_scan':
		case 'start_scan':
			// The engine runs scans in the desktop app; a plain browser has none.
			throw notAvailable(
				'not_available_yet',
				'Scanning runs in the desktop app. Here you can play a recorded scan instead.',
				'A plain browser has no engine: nothing can be fetched or saved.'
			);
		case 'watch_quit':
			// A browser tab just closes; there is never a request to send.
			return null;
		case 'quit_app':
			throw notAvailable('not_available_yet', 'Quitting is for the desktop app.');
		case 'build_profile':
			throw notAvailable('not_available_yet', 'Building a profile runs in the desktop app.', 'A plain browser has no engine and no model.');
		case 'ai_save': {
			const patch: SettingsPatch = {
				'ai.model': String(args.model ?? ''),
				'ai.base_url': String(args.base_url ?? '')
			};
			const extra: SettingsPatch = Object.fromEntries(
				(['models_dir', 'server_binary', 'temperature', 'provider'] as const)
					.filter((name) => args[name] !== undefined && args[name] !== null)
					.map((name) => [`ai.${name}`, args[name] as string | number])
			);
			applyPatch({ ...patch, ...extra });
			return settingsView();
		}
		case 'ai_discover':
			throw notAvailable('not_available_yet', 'Model setup runs in the desktop app.', 'A plain browser cannot reach a llama-server.');
		case 'ai_setup_close':
			return null;
		case 'pick_folder':
		case 'pick_file':
			throw notAvailable('not_available_yet', 'Choosing a file needs the desktop app.');
		case 'set_api_key': {
			const provider = String(args.provider ?? '');
			if (String(args.api_key ?? '').trim() === '') throw notAvailable('invalid_input', 'api_key: the key is empty');
			// Kept in memory only, and only as a yes/no: the mock never holds a key.
			mockKeys.add(provider);
			return null;
		}
		case 'has_api_key':
			return mockKeys.has(String(args.provider ?? ''));
		case 'delete_api_key':
			return mockKeys.delete(String(args.provider ?? ''));
		case 'cloud_state':
		case 'grant_cloud_consent':
		case 'revoke_cloud_consent': {
			const provider = String(args.provider ?? '');
			const baseUrl = String(args.base_url ?? '').trim().replace(/\/+$/, '');
			const grant = `${provider} ${baseUrl}`;
			if (cmd === 'grant_cloud_consent') mockConsent.add(grant);
			if (cmd === 'revoke_cloud_consent') mockConsent.delete(grant);
			return { provider, base_url: baseUrl, has_key: mockKeys.has(provider), consented: mockConsent.has(grant) };
		}
		case 'list_cloud_models':
			return listCloudModels(String(args.provider ?? ''), trimUrl(args.base_url));
		case 'cloud_quota':
			return cloudQuota();
		case 'start_calibration':
			// Calibrating makes real requests to every site; a plain browser has no engine.
			throw notAvailable(
				'not_available_yet',
				'Calibrating runs in the desktop app.',
				'A plain browser has no engine: nothing can be fetched or saved.'
			);
		case 'check_update':
			return { available: false, current: MOCK_APP_STATUS.app_version };
		case 'install_update':
			throw LATER('Updates');
		default:
			throw notAvailable('internal', `Unknown command: ${cmd}`);
	}
}
