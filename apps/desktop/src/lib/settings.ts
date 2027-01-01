// Pure helpers for Settings (every group, Stealth browser and Calibration
// included) and the first-run Welcome (TAURI_UI_DESIGN.md 7.4-7.7, 7.9;
// TAURI_UI_PLAN.md 3.1, 3.4-3.9). No DOM, no API calls: the routes load data
// and the components draw it; everything that decides something lives here
// so it can be tested.

import type {
	AppError,
	CalibrationEvent,
	CalibrationRow,
	Density,
	InstallEvent,
	SettingsPatch,
	SettingsValues,
	SettingsView,
	TransportChoice
} from './api/types';
import type { IconName } from './icons/paths';
import { elapsedLabel, plural } from './format';

// ------------------------------------------------------------------ Groups

export type GroupId = 'scanning' | 'ai' | 'appearance' | 'browser' | 'calibration' | 'data';

export type Group = { id: GroupId; label: string; icon: IconName; /** What else people call it, for the palette's search. */ keywords?: readonly string[] };

/** The vertical tab list: the three groups about scanning first, then the AI,
 * then the app itself. */
export const GROUPS: readonly Group[] = [
	{ id: 'scanning', label: 'Scanning', icon: 'radar', keywords: ['fetching', 'timeout', 'proxy', 'nsfw', 'diagnostics'] },
	{ id: 'browser', label: 'Stealth browser', icon: 'globe', keywords: ['chromium', 'install', 'download'] },
	{ id: 'calibration', label: 'Calibration', icon: 'sliders', keywords: ['sites', 'tiers'] },
	{ id: 'ai', label: 'AI model', icon: 'cpu', keywords: ['model setup', 'cloud provider', 'api key', 'llama', 'llm', 'server address', 'endpoint'] },
	{ id: 'appearance', label: 'Appearance', icon: 'palette', keywords: ['theme', 'density'] },
	{ id: 'data', label: 'Data & updates', icon: 'database', keywords: ['database', 'version'] }
];

export const DEFAULT_GROUP: GroupId = 'scanning';

/** `?group=` from the URL; anything unknown is the first group. */
export function parseGroup(value: string | null | undefined): GroupId {
	return GROUPS.some((g) => g.id === value) ? (value as GroupId) : DEFAULT_GROUP;
}

// ----------------------------------------------------------------- Density

/** Owner choice 9.2: comfortable by default, compact one click away. */
export const DEFAULT_DENSITY: Density = 'comfortable';

export function resolveDensity(value: unknown): Density {
	// A stored choice always wins; only a missing or unknown value takes the default.
	return value === 'compact' || value === 'comfortable' ? value : DEFAULT_DENSITY;
}

// ----------------------------------------------------------------- Themes

/** Only solarized-light is light (themes/solarized-light.css). */
export function themeTone(name: string): 'Light' | 'Dark' {
	return name === 'solarized-light' ? 'Light' : 'Dark';
}

// ------------------------------------------------------------------ Draft

/** The keys Settings edits, as dotted names (the SettingsPatch keys).
 * Not here: ai.api_key_env and ai.requests_per_minute (cleared when the
 * provider changes), output.color, and ai.context_length, which is preserved
 * but never reaches a model, so a control for it would promise something it
 * does not do. */
export const EDITABLE_KEYS = [
	'scan.transport',
	'scan.concurrency',
	'scan.timeout',
	'scan.proxy',
	'scan.nsfw',
	'ai.provider',
	'ai.model',
	'ai.base_url',
	'ai.models_dir',
	'ai.server_binary',
	'ai.temperature',
	'output.theme',
	'output.density',
	'output.verbose',
	'update.check_on_startup'
] as const;

/** The provider the config stores for a model on this PC (llama-server). */
export const LOCAL_PROVIDER = 'llamacpp';

export type SettingKey = (typeof EDITABLE_KEYS)[number];
export type SettingValue = string | number | boolean | null;
export type Draft = { readonly [K in SettingKey]: SettingValue };

/** The values a row shows: stored values, with the AI section's defaults
 * when there is no `[ai]` section yet. */
export function draftFrom(values: SettingsValues, defaults: SettingsValues): Draft {
	const ai = values.ai ?? defaults.ai;
	return {
		'scan.transport': values.scan.transport,
		'scan.concurrency': values.scan.concurrency,
		'scan.timeout': values.scan.timeout,
		'scan.proxy': values.scan.proxy,
		'scan.nsfw': values.scan.nsfw,
		'ai.provider': ai?.provider ?? LOCAL_PROVIDER,
		'ai.model': ai?.model ?? '',
		'ai.base_url': ai?.base_url ?? '',
		'ai.models_dir': ai?.models_dir ?? null,
		'ai.server_binary': ai?.server_binary ?? null,
		'ai.temperature': ai?.temperature ?? 0.1,
		'output.theme': values.output.theme,
		'output.density': resolveDensity(values.output.density),
		'output.verbose': values.output.verbose,
		'update.check_on_startup': values.update.check_on_startup
	};
}

/** Empty text counts as "not set" for the optional text settings. */
function normal(key: SettingKey, value: SettingValue): SettingValue {
	if ((key === 'scan.proxy' || key === 'ai.models_dir' || key === 'ai.server_binary') && typeof value === 'string' && value.trim() === '') return null;
	if (typeof value === 'string') return value.trim();
	return value;
}

export function sameValue(key: SettingKey, a: SettingValue, b: SettingValue): boolean {
	return normal(key, a) === normal(key, b);
}

export function withValue(draft: Draft, key: SettingKey, value: SettingValue): Draft {
	return { ...draft, [key]: value };
}

/** Keys edited and not saved yet, in row order. */
export function changedKeys(draft: Draft, saved: Draft): SettingKey[] {
	return EDITABLE_KEYS.filter((key) => !sameValue(key, draft[key], saved[key]));
}

/** What a saved AI model is made of. The file needs all three together. */
const AI_CHOICE: readonly SettingKey[] = ['ai.provider', 'ai.model', 'ai.base_url'];

/** Only the changed keys (SettingsPatch: absent = leave alone). The AI's
 * provider, model and address go together, because a file with one of them
 * missing does not load; another provider also drops the old one's key
 * variable and pacing. */
export function patchFor(draft: Draft, saved: Draft): SettingsPatch {
	const changed = changedKeys(draft, saved);
	const ai = changed.some((key) => key.startsWith('ai.'));
	const keys = EDITABLE_KEYS.filter((key) => changed.includes(key) || (ai && AI_CHOICE.includes(key)));
	return {
		...Object.fromEntries(keys.map((key) => [key, normal(key, draft[key])])),
		...(changed.includes('ai.provider') ? { 'ai.api_key_env': null, 'ai.requests_per_minute': null } : {})
	};
}

/** How many changes the person made: choosing another provider also changes
 * the model and the address, and counts once. */
export function changeCount(keys: readonly SettingKey[]): number {
	if (!keys.includes('ai.provider')) return keys.length;
	return keys.filter((key) => !AI_CHOICE.includes(key)).length + 1;
}

/** Which groups hold a changed key (the dot on a tab). */
export function groupOf(key: SettingKey): GroupId {
	if (key.startsWith('scan.')) return 'scanning';
	if (key.startsWith('ai.')) return 'ai';
	if (key === 'update.check_on_startup') return 'data';
	if (key === 'output.verbose') return 'scanning';
	return 'appearance';
}

export function dirtyGroups(keys: readonly SettingKey[]): ReadonlySet<GroupId> {
	return new Set(keys.map(groupOf));
}

/** The values after a patch, for a save that lasts only this session (the
 * engine cannot write the file in this build). Keys the patch does not name
 * keep their stored value; the AI section is created from its defaults when
 * the patch touches it and the file had none. */
export function applyPatch(values: SettingsValues, defaults: SettingsValues, patch: SettingsPatch): SettingsValues {
	const read = (section: string): Record<string, unknown> | null => {
		if (section === 'scan') return values.scan;
		if (section === 'ai') return values.ai;
		if (section === 'output') return values.output;
		if (section === 'update') return values.update;
		return null;
	};
	const fallback = (section: string): Record<string, unknown> => {
		if (section === 'ai') return defaults.ai ?? {};
		return read(section) ?? {};
	};
	let scan: Record<string, unknown> = values.scan;
	let ai: Record<string, unknown> | null = values.ai;
	let output: Record<string, unknown> = values.output;
	let update: Record<string, unknown> = values.update;
	for (const [dotted, value] of Object.entries(patch)) {
		const [section, name] = dotted.split('.');
		if (!section || !name) continue;
		const base = (section === 'ai' ? ai : read(section)) ?? fallback(section);
		const next = { ...base, [name]: value };
		if (section === 'scan') scan = next;
		else if (section === 'ai') ai = next;
		else if (section === 'output') output = next;
		else if (section === 'update') update = next;
	}
	return {
		scan: scan as SettingsValues['scan'],
		ai: ai as SettingsValues['ai'],
		output: output as SettingsValues['output'],
		update: update as SettingsValues['update']
	};
}


// ------------------------------------------------------- Showing a value

export const TRANSPORT_NAMES: Record<TransportChoice, string> = {
	auto: 'Auto',
	browser: 'Browser',
	http: 'Fast mode'
};

/** A value as the Reset tooltip and aria-label say it ("60 s", "not set"). */
export function valueLabel(key: SettingKey, value: SettingValue): string {
	const v = normal(key, value);
	if (key === 'scan.timeout' && typeof v === 'number') return `${v} s`;
	if (key === 'scan.transport' && typeof v === 'string') return TRANSPORT_NAMES[v as TransportChoice] ?? v;
	if (key === 'scan.proxy' || key === 'ai.models_dir' || key === 'ai.server_binary') return v === null ? 'none' : String(v);
	if (key === 'ai.model') return v === null || v === '' ? 'not set' : String(v);
	if (typeof v === 'boolean') return v ? 'on' : 'off';
	if (key === 'ai.temperature' && typeof v === 'number') return v.toFixed(1);
	if (v === null) return 'not set';
	return String(v);
}

/** Lower-case setting names for "Reset <name> to default (<value>)". */
export const SETTING_NAMES: Record<SettingKey, string> = {
	'scan.transport': 'fetching',
	'scan.concurrency': 'sites at a time',
	'scan.timeout': 'timeout',
	'scan.proxy': 'proxy',
	'scan.nsfw': 'NSFW sites',
	'ai.provider': 'provider',
	'ai.model': 'model',
	'ai.base_url': 'server address',
	'ai.models_dir': 'models folder',
	'ai.server_binary': 'llama-server',
	'ai.temperature': 'temperature',
	'output.theme': 'theme',
	'output.density': 'density',
	'output.verbose': 'show diagnostics by default',
	'update.check_on_startup': 'check for updates on startup'
};

export function resetLabel(key: SettingKey, defaultValue: SettingValue): string {
	return `Reset ${SETTING_NAMES[key]} to default (${valueLabel(key, defaultValue)})`;
}

export function unsavedLabel(count: number): string {
	return plural(count, 'unsaved change');
}

/** "http://host[:port][/path]" with nothing that is not a URL character.
 * Empty is allowed where the setting is optional (proxy). */
export function urlProblem(value: SettingValue, { optional }: { optional: boolean }): string | null {
	const text = typeof value === 'string' ? value.trim() : '';
	if (text === '') return optional ? null : 'Type an address, like http://127.0.0.1:8080.';
	if (!/^(https?|socks5h?):\/\/[^\s/?#]+(:\d{1,5})?([/?#]\S*)?$/i.test(text)) {
		return optional
			? 'A proxy looks like http://127.0.0.1:3128 or socks5://127.0.0.1:1080.'
			: 'An address looks like http://127.0.0.1:8080.';
	}
	return null;
}

// ---------------------------------------------------------- Calibration

/** Doc 7.7 / plan 3.8: stale = older than 14 days (or the rule changed,
 * which the engine reports in `stale`). */
export const CALIBRATION_TTL_DAYS = 14;
const DAY_MS = 86_400_000;

export type TierFilter = 'all' | CalibrationRow['tier'];

export type TierCounts = { http: number; browser: number; unverified: number; stale: number };

export function tierCounts(rows: readonly CalibrationRow[]): TierCounts {
	const counts: TierCounts = { http: 0, browser: 0, unverified: 0, stale: 0 };
	for (const row of rows) {
		if (row.tier === 'http') counts.http += 1;
		else if (row.tier === 'browser') counts.browser += 1;
		else counts.unverified += 1;
		if (row.stale) counts.stale += 1;
	}
	return counts;
}

/** The newest calibration time, for "Calibrated 3 days ago". */
export function latestCalibration(rows: readonly CalibrationRow[]): string | null {
	let best: string | null = null;
	let bestMs = -Infinity;
	for (const row of rows) {
		const ms = row.calibrated_at ? Date.parse(row.calibrated_at) : Number.NaN;
		if (!Number.isNaN(ms) && ms > bestMs) {
			bestMs = ms;
			best = row.calibrated_at;
		}
	}
	return best;
}

/** Whole days since `iso` (null when there is no readable date). */
export function ageDays(iso: string | null, now: Date): number | null {
	const ms = iso ? Date.parse(iso) : Number.NaN;
	if (Number.isNaN(ms)) return null;
	return Math.max(0, Math.floor((now.getTime() - ms) / DAY_MS));
}

/** The date tooltip / read-out header: "Fresh · stale in 11 days" or
 * "Stale · 6 days over". */
export function staleness(row: CalibrationRow, now: Date): { stale: boolean; head: string; hint: string } {
	const age = ageDays(row.calibrated_at, now);
	if (row.stale) {
		const over = age === null ? null : age - CALIBRATION_TTL_DAYS;
		return {
			stale: true,
			head: over !== null && over > 0 ? `Stale · ${plural(over, 'day')} over` : "Stale · the site's rule changed",
			hint: 'Its answer may be out of date. Tick the row, then Calibrate selected.'
		};
	}
	const left = age === null ? CALIBRATION_TTL_DAYS : Math.max(0, CALIBRATION_TTL_DAYS - age);
	return {
		stale: false,
		head: `Fresh · stale in ${plural(left, 'day')}`,
		hint: 'Nothing to do. It is re-checked when you calibrate all.'
	};
}

export function filterCalibrations(rows: readonly CalibrationRow[], query: string, tier: TierFilter): CalibrationRow[] {
	const q = query.trim().toLowerCase();
	return rows.filter((row) => (tier === 'all' || row.tier === tier) && (q === '' || row.site_name.toLowerCase().includes(q)));
}

/** The reason vocabulary (7.7), with its plain explanation. Unknown codes
 * are shown as they are, with underscores as spaces. */
export const REASONS: Record<string, { label: string; text: string }> = {
	undecided: { label: 'undecided', text: 'The two methods disagreed and a retry did not settle it.' },
	blocked: { label: 'blocked', text: 'The site refused both methods.' },
	unstable: { label: 'unstable', text: 'The same method gave different answers on repeat.' },
	network_error: { label: 'network error', text: 'The site did not answer.' },
	claimed_both: { label: 'claimed both', text: 'Every account looked present, even one that cannot exist.' },
	absent_everywhere: { label: 'absent everywhere', text: 'Neither method ever found the test account.' },
	needs_browser: { label: 'needs the browser', text: 'Not checked: the stealth browser is not installed.' }
};

/** One calibration run as the page shows it, folded from its events. */
export type CalibrationRunState = {
	jobId: string | null;
	running: boolean;
	total: number;
	/** Sites saved this run (one `site` event each). */
	saved: number;
	outcome: 'completed' | 'interrupted' | 'failed' | null;
	error: AppError | null;
	/** Why the browser could not be had, when it could not. */
	browserError: AppError | null;
	notCalibrated: string[];
};

export const IDLE_CALIBRATION: CalibrationRunState = {
	jobId: null,
	running: false,
	total: 0,
	saved: 0,
	outcome: null,
	error: null,
	browserError: null,
	notCalibrated: []
};

/** A run that was asked for and has not sent `started` yet. */
export function startingCalibration(jobId: string | null = null): CalibrationRunState {
	return { ...IDLE_CALIBRATION, jobId, running: true };
}

export function calibrationStep(state: CalibrationRunState, event: CalibrationEvent): CalibrationRunState {
	switch (event.type) {
		case 'started':
			return { ...state, jobId: event.job_id, running: true, total: event.total };
		case 'site':
			return { ...state, saved: state.saved + 1 };
		case 'browser_status':
			return event.state === 'unavailable' ? { ...state, browserError: event.error ?? null } : state;
		case 'message':
			return state;
		case 'finished':
			return {
				...state,
				running: false,
				outcome: event.outcome,
				error: event.error ?? null,
				notCalibrated: event.not_calibrated_sites ?? []
			};
	}
}

/** What the run says when it ends (also the one live announcement). */
export function calibrationEndLine(state: CalibrationRunState): string | null {
	const saved = `${plural(state.saved, 'site')} ${state.saved === 1 ? 'was' : 'were'} saved.`;
	if (state.outcome === 'interrupted') return `Calibration stopped. ${saved}`;
	if (state.outcome === 'completed') return `Calibration finished. ${saved}`;
	if (state.outcome === 'failed') return `Calibration could not run${state.error ? `: ${state.error.message}` : '.'}`;
	return null;
}

/** The running line's timing: "2m05s elapsed · about 9 minutes left". The
 * estimate is the pace so far carried over the sites left, so it is shown only
 * once enough sites are saved to have a pace (5, and a tenth of the run), and
 * never at the end. Sites that need the browser run last and are slower, so it
 * is rounded up to whole minutes rather than claiming precision it lacks. */
export function calibrationTimeLine(saved: number, total: number, elapsedMs: number | null): string | null {
	if (elapsedMs === null) return null;
	const clock = `${elapsedLabel(elapsedMs)} elapsed`;
	const enough = saved >= Math.max(5, Math.ceil(total / 10));
	if (!enough || saved >= total || elapsedMs <= 0) return clock;
	const left = (elapsedMs / saved) * (total - saved);
	if (left < 60_000) return `${clock} · under a minute left`;
	return `${clock} · about ${plural(Math.ceil(left / 60_000), 'minute')} left`;
}

/** "Reddit, Steam, Duolingo and SoundCloud", or "a, b, c, d and 2 more"
 * past `shown` names. */
export function namesLine(names: readonly string[], shown = 4): string {
	if (names.length <= 1) return names[0] ?? '';
	if (names.length <= shown) return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1] ?? ''}`;
	return `${names.slice(0, shown).join(', ')} and ${names.length - shown} more`;
}

export function reasonInfo(code: string | null): { label: string; text: string } | null {
	if (code === null || code.trim() === '') return null;
	return REASONS[code] ?? { label: code.replaceAll('_', ' '), text: '' };
}

// ------------------------------------------------------- Stealth browser

/** Every state of the one card on Settings → Stealth browser (7.5). */
export type BrowserView =
	| 'unknown'
	| 'not_installed'
	| 'downloading'
	| 'cancelled'
	| 'verifying'
	| 'installed'
	| 'override'
	| 'override_missing'
	| 'unsupported'
	| 'verification_failed'
	| 'blocked';

export type InstallState = {
	view: BrowserView;
	jobId: string | null;
	downloaded: number;
	total: number | null;
	error: { message: string; detail?: string } | null;
};

/** The card's state before anything is done: from `app_status.browser`, or
 * `unknown` when this build cannot tell (it has no browser state yet). */
export function browserViewFrom(state: string | undefined): BrowserView {
	switch (state) {
		case 'installed':
		case 'not_installed':
		case 'override':
		case 'override_missing':
		case 'unsupported':
			return state;
		default:
			return 'unknown';
	}
}

export function initialInstall(view: BrowserView): InstallState {
	return { view, jobId: null, downloaded: 0, total: null, error: null };
}

/** One install event applied to the card's state. */
export function installStep(state: InstallState, event: InstallEvent): InstallState {
	switch (event.type) {
		case 'started':
			return { ...state, view: 'downloading', jobId: event.job_id, downloaded: 0, total: event.total_bytes, error: null };
		case 'progress':
			return { ...state, view: 'downloading', downloaded: event.downloaded_bytes, total: event.total_bytes ?? state.total };
		case 'verifying':
		case 'unpacking':
			return { ...state, view: 'verifying' };
		case 'warning':
			return state;
		case 'finished': {
			if (event.outcome === 'installed') return { ...state, view: 'installed', jobId: null, error: null };
			if (event.outcome === 'cancelled') return { ...state, view: 'cancelled', jobId: null, error: null };
			const error = event.error ? { message: event.error.message, detail: event.error.detail } : { message: 'The download failed.' };
			const code = event.error?.code;
			const view: BrowserView =
				code === 'browser_verification_failed' ? 'verification_failed' : code === 'browser_blocked' || code === 'browser_launch_failed' ? 'blocked' : 'not_installed';
			return { ...state, view, jobId: null, error };
		}
	}
}

/** "562 MB", "1.4 GB" (decimal units, as download sizes are quoted). */
export function bytesLabel(bytes: number | null | undefined): string {
	if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes < 0) return 'unknown size';
	if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
	return `${Math.round(bytes / 1e6)} MB`;
}

/** "231 MB of 562 MB · 41%". */
export function progressLabel(downloaded: number, total: number | null): { text: string; percent: number | null } {
	if (total === null || total <= 0) return { text: `${bytesLabel(downloaded)} so far`, percent: null };
	const percent = Math.max(0, Math.min(100, Math.round((downloaded / total) * 100)));
	return { text: `${bytesLabel(downloaded)} of ${bytesLabel(total)} · ${percent}%`, percent };
}

/** The measured size (plan 3.1) when the engine's notice has none. */
export const BROWSER_SIZE_BYTES = 562_000_000;

// ------------------------------------------------------------- Wording

/** Doc 7.3 "Fast mode", standing alone. */
export const FAST_MODE_ALONE =
	'Fast mode can miss accounts on sites like Instagram.';

export const ENGINE_REASON = 'Needs the new engine, which arrives in a later version.';

// ------------------------------------------------------------- Welcome

export type FetchChoice = 'browser' | 'fast' | 'later';
export type AiChoice = 'model' | 'none';

/** Step 3's "what you chose", one line each (7.9). */
export function welcomeSummary(fetching: FetchChoice, ai: AiChoice): { title: string; text: string; noBrowserTag: boolean }[] {
	const fetchLine =
		fetching === 'fast'
			? { title: 'Fetching: fast mode for now', text: 'No download. Results are marked', noBrowserTag: true }
			: fetching === 'browser'
				? { title: 'Fetching: the stealth browser', text: '', noBrowserTag: false }
				: { title: 'Fetching: Auto, decided later', text: 'sift asks when a scan needs the browser.', noBrowserTag: false };
	const aiLine =
		ai === 'model'
			? { title: 'AI: set it up next', text: '', noBrowserTag: false }
			: { title: 'AI: none for now', text: 'You can set it up later in Settings.', noBrowserTag: false };
	return [fetchLine, aiLine];
}

/** The transport a Welcome choice saves; `later` keeps Auto. */
export function transportFor(fetching: FetchChoice): TransportChoice {
	return fetching === 'fast' ? 'http' : 'auto';
}
