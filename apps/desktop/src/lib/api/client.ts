// One typed function per engine command (the full planned set, including the
// ones later versions add). Every command goes through `call`, the single
// invoke wrapper:
//
// - inside Tauri, commands the Rust side implements go to Tauri's `invoke`;
// - everything else (a plain browser under `npm run dev`, the unit tests, and
//   commands the Rust side does not have yet) is answered by `mock.ts`.
//
// `dataSource(cmd)` tells a screen whether it is showing real data or sample
// data, so a placeholder can say so instead of passing fixtures off as real.

import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import { mockInvoke } from './mock';
import type {
	AccountState,
	AiDiscovery,
	AppError,
	AppStatus,
	BuildProfileRequest,
	BrowserState,
	CalibrationEvent,
	CalibrationRequest,
	CalibrationRow,
	CaseSummary,
	CloudModelListing,
	CloudQuota,
	CloudState,
	DeleteResult,
	ErrorCode,
	ExportFormat,
	ExportResult,
	InstallEvent,
	JobStarted,
	LicenseNotice,
	LinkSuggestion,
	PersonSummary,
	PersonView,
	PickResult,
	QuitRequest,
	RecordView,
	RevealTarget,
	ScanEvent,
	ScanPlan,
	ScanRequest,
	SettingsPatch,
	SettingsView,
	SetupEvent,
	SharedFact,
	SiteExtraction,
	SiteInfo,
	UpdateCheck,
	UsernameListing,
	WindowAction,
	WindowState
} from './types';

/** Commands the Rust side of THIS build implements: the read-only Viewer, the
 * Field Desk reads, the writes that need no engine (`save_settings`,
 * `ai_save`, `delete_username`), the live scan (`plan_scan`, `start_scan`,
 * `cancel_job`, `attach_job`), the quit confirmation (`watch_quit`,
 * `quit_app`), the click on a scan's notification (`watch_alert`), the title bar
 * (`watch_window`, `window_action`, `place_maximize_button`), and the AI
 * (`build_profile`, Model setup, hosted-provider keys
 * and consent). Must match `COMMANDS` in
 * src-tauri/build.rs, the handler list in src-tauri/src/lib.rs and
 * capabilities/main.json. */
export const NATIVE_COMMANDS: ReadonlySet<string> = new Set([
	'app_status',
	'check_update',
	'list_usernames',
	'get_record',
	'get_extractions',
	'export_record',
	'open_external',
	'reveal_path',
	'list_cases',
	'list_sites',
	'shared_facts',
	'get_settings',
	'get_calibrations',
	'save_settings',
	'ai_save',
	'delete_username',
	'plan_scan',
	'start_scan',
	'cancel_job',
	'attach_job',
	'watch_quit',
	'watch_alert',
	'watch_window',
	'window_action',
	'place_maximize_button',
	'quit_app',
	'build_profile',
	'ai_discover',
	'ai_setup_close',
	'pick_folder',
	'pick_file',
	'set_api_key',
	'has_api_key',
	'delete_api_key',
	'cloud_state',
	'grant_cloud_consent',
	'revoke_cloud_consent',
	'list_cloud_models',
	'cloud_quota',
	'browser_license_notice',
	'install_browser',
	'remove_browser',
	'start_calibration',
	'list_people',
	'get_person',
	'get_person_extractions',
	'suggest_links',
	'create_person',
	'rename_person',
	'delete_person',
	'link_usernames',
	'unlink_username',
	'set_account_state',
	'remove_fact',
	'restore_fact'
]);

export type DataSource = 'engine' | 'sample';

let forceMock = false;

/** Tests and the dev "sample data" switch can force the mock even in Tauri. */
export function setForceMock(value: boolean): void {
	forceMock = value;
}

function inTauri(): boolean {
	try {
		return !forceMock && isTauri();
	} catch {
		return false;
	}
}

export function dataSource(cmd: string): DataSource {
	return inTauri() && NATIVE_COMMANDS.has(cmd) ? 'engine' : 'sample';
}

const ERROR_CODES: ReadonlySet<string> = new Set<ErrorCode>([
	'busy', 'not_found', 'invalid_input', 'config_unreadable', 'config_newer_version',
	'config_save_failed', 'database_unavailable', 'manifest_unavailable', 'browser_not_installed',
	'browser_consent_required', 'browser_unsupported_platform', 'browser_override_missing',
	'browser_download_failed', 'browser_verification_failed', 'browser_launch_failed',
	'browser_blocked', 'browser_crashed', 'ai_not_configured', 'ai_endpoint_unreachable', 'ai_server_not_found',
	'ai_no_models', 'ai_model_failed', 'ai_consent_required', 'ai_key_missing', 'ai_key_rejected',
	'ai_quota_exhausted', 'ai_rate_limited', 'proxy_invalid', 'update_failed', 'cancelled',
	'not_available_yet', 'internal'
]);

export function isAppError(value: unknown): value is AppError {
	return (
		typeof value === 'object' &&
		value !== null &&
		typeof (value as { code?: unknown }).code === 'string' &&
		ERROR_CODES.has((value as { code: string }).code) &&
		typeof (value as { message?: unknown }).message === 'string'
	);
}

/** Whatever was thrown, as an AppError. Tauri rejects with the command's
 * serialised error, or with a plain string for IPC/permission failures. */
export function toAppError(thrown: unknown): AppError {
	if (isAppError(thrown)) return thrown;
	const detail = thrown instanceof Error ? thrown.message : String(thrown);
	return { code: 'internal', message: 'Something went wrong talking to the engine.', detail };
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
	try {
		if (inTauri() && NATIVE_COMMANDS.has(cmd)) {
			return await invoke<T>(cmd, args);
		}
		return (await mockInvoke(cmd, args)) as T;
	} catch (thrown) {
		throw toAppError(thrown);
	}
}

/** A stream command: hands the engine a Channel inside Tauri; the mock never
 * accepts a stream in M0 (all of them are `not_available_yet`). */
async function callStream<T, E>(
	cmd: string,
	args: Record<string, unknown>,
	onEvent: (event: E) => void
): Promise<T> {
	if (inTauri() && NATIVE_COMMANDS.has(cmd)) {
		const channel = new Channel<E>(onEvent);
		return call<T>(cmd, { ...args, on_event: channel });
	}
	return call<T>(cmd, args);
}

// ---------------------------------------------------- App and environment

export const appStatus = () => call<AppStatus>('app_status');
export const revealPath = (which: RevealTarget) => call<null>('reveal_path', { which });
export const openExternal = (url: string) => call<null>('open_external', { url });

// --------------------------------------------------------- Library reads

export const listUsernames = () => call<UsernameListing[]>('list_usernames');
export const getRecord = (username: string) => call<RecordView>('get_record', { username });
export const getExtractions = (username: string) =>
	call<SiteExtraction[]>('get_extractions', { username });
export const getCalibrations = () => call<CalibrationRow[]>('get_calibrations');
export const listCases = () => call<CaseSummary[]>('list_cases');
export const listSites = () => call<SiteInfo[]>('list_sites');
export const sharedFacts = () => call<SharedFact[]>('shared_facts');

// -------------------------------------------------------- Library writes

export const deleteUsername = (username: string) =>
	call<DeleteResult>('delete_username', { username });
/** Rust opens the Save dialog and writes the file. `json` is `show --json`
 * (refused with `not_available_yet` until the engine knows the analysis
 * counts); `txt` is the CLI's `--txt` list of found accounts. */
export const exportRecord = (username: string, format: ExportFormat = 'json') =>
	call<ExportResult>('export_record', { username, format });

// --------------------------------------------------------------- People

export const listPeople = () => call<PersonSummary[]>('list_people');
export const getPerson = (name: string) => call<PersonView>('get_person', { name });
export const getPersonExtractions = (name: string) =>
	call<SiteExtraction[]>('get_person_extractions', { name });
export const suggestLinks = () => call<LinkSuggestion[]>('suggest_links');
/** Answers the name as stored (surrounding and repeated spaces dropped). */
export const createPerson = (name: string, usernames: string[]) =>
	call<string>('create_person', { name, usernames });
export const renamePerson = (name: string, newName: string) =>
	call<string>('rename_person', { name, new_name: newName });
/** Removes the group and its profile, never a username or a scan. */
export const deletePerson = (name: string) => call<string[]>('delete_person', { name });
export const linkUsernames = (name: string, usernames: string[]) =>
	call<null>('link_usernames', { name, usernames });
export const unlinkUsername = (name: string, username: string) =>
	call<null>('unlink_username', { name, username });

// ---------------------------------------------------------- Corrections

/** Say whose an account is; null goes back to the automatic decision. */
export const setAccountState = (username: string, siteName: string, state: AccountState | null) =>
	call<null>('set_account_state', { username, site_name: siteName, state });
/** Leave a fact out of these usernames' profiles, whichever page says it. */
export const removeFact = (usernames: string[], field: string, value: string) =>
	call<null>('remove_fact', { usernames, field, value });
export const restoreFact = (usernames: string[], field: string, value: string) =>
	call<null>('restore_fact', { usernames, field, value });

// -------------------------------------------------------------- Settings

export const getSettings = () => call<SettingsView>('get_settings');
export const saveSettings = (patch: SettingsPatch) => call<SettingsView>('save_settings', { patch });

// ------------------------------------------------------- Stealth browser

export const browserLicenseNotice = () => call<LicenseNotice>('browser_license_notice');
export const installBrowser = (acceptedNoticeId: string, onEvent: (e: InstallEvent) => void) =>
	callStream<BrowserState, InstallEvent>(
		'install_browser',
		{ accepted_notice_id: acceptedNoticeId },
		onEvent
	);
export const cancelJob = (jobId: string) => call<null>('cancel_job', { job_id: jobId });
export const attachJob = (jobId: string, onEvent: (e: ScanEvent) => void) =>
	callStream<null, ScanEvent>('attach_job', { job_id: jobId }, onEvent);
/** A reloaded window re-attaching to a running browser download. */
export const attachInstall = (jobId: string, onEvent: (e: InstallEvent) => void) =>
	callStream<null, InstallEvent>('attach_job', { job_id: jobId }, onEvent);
export const removeBrowser = () => call<BrowserState>('remove_browser');

// ------------------------------------------------------------------ Scan

export const planScan = (username: string, analyse: boolean) =>
	call<ScanPlan>('plan_scan', { username, analyse });
export const startScan = (request: ScanRequest, onEvent: (e: ScanEvent) => void) =>
	callStream<JobStarted, ScanEvent>('start_scan', { request }, onEvent);

// ------------------------------------------------------------------ Quit

/** Register once at start-up. Closing the window during a scan then arrives
 * here instead of closing; the mock never sends one (a browser tab just closes). */
export const watchQuit = (onRequest: (r: QuitRequest) => void) =>
	callStream<null, QuitRequest>('watch_quit', {}, onRequest);
/** "Stop and quit": the engine cancels the scan, waits for it to end (10 s at
 * most) and exits. */
export const quitApp = () => call<null>('quit_app');

// ---------------------------------------------------- The scan-ended alert

/** Register once at start-up. The engine shows a Windows notification when a
 * scan ends while another program is in use; `onClick` is its click, sent once
 * the window is in front again. The mock never sends one. */
export const watchAlert = (onClick: () => void) => callStream<null, null>('watch_alert', {}, () => onClick());

// ----------------------------------------------------------- The title bar

/** Register once at start-up: the window's state now, then every change. The
 * mock never sends one, so a browser tab shows no window buttons. */
export const watchWindow = (onState: (s: WindowState) => void) =>
	callStream<null, WindowState>('watch_window', {}, onState);
/** `close` asks: during a scan it arrives at `watchQuit` instead. */
export const windowAction = (action: WindowAction) => call<null>('window_action', { action });
/** Physical pixels, `right` from the window's right edge. Windows opens its
 * layout menu there, and reports the pointer back as `maximize_button`. */
export const placeMaximizeButton = (place: { right: number; top: number; width: number; height: number }) =>
	call<null>('place_maximize_button', { place });

// --------------------------------------------------------------- Profile

export const buildProfile = (request: BuildProfileRequest, onEvent: (e: ScanEvent) => void) =>
	callStream<JobStarted, ScanEvent>('build_profile', { ...request }, onEvent);

// ----------------------------------------------------------- Model setup

export const aiDiscover = (
	options: { base_url?: string; models_dir?: string; server_binary?: string },
	onEvent: (e: SetupEvent) => void
) => callStream<AiDiscovery, SetupEvent>('ai_discover', { ...options }, onEvent);
export const aiSave = (values: {
	model: string;
	base_url: string;
	models_dir?: string;
	server_binary?: string;
	temperature?: number;
	/** Absent = the local llama-server. */
	provider?: string;
}) => call<SettingsView>('ai_save', { ...values });
export const aiSetupClose = () => call<null>('ai_setup_close');
export const pickFolder = (purpose: 'models_dir' | 'server_binary') =>
	call<PickResult>('pick_folder', { purpose });
export const pickFile = (purpose: 'models_dir' | 'server_binary') =>
	call<PickResult>('pick_file', { purpose });

// ------------------------------------------------------- Hosted providers

/** The key goes to the OS credential store and never comes back. */
export const setApiKey = (provider: string, apiKey: string) =>
	call<null>('set_api_key', { provider, api_key: apiKey });
export const hasApiKey = (provider: string) => call<boolean>('has_api_key', { provider });
export const deleteApiKey = (provider: string) => call<boolean>('delete_api_key', { provider });
export const cloudState = (provider: string, baseUrl: string) =>
	call<CloudState>('cloud_state', { provider, base_url: baseUrl });
export const grantCloudConsent = (provider: string, baseUrl: string) =>
	call<CloudState>('grant_cloud_consent', { provider, base_url: baseUrl });
export const revokeCloudConsent = (provider: string, baseUrl: string) =>
	call<CloudState>('revoke_cloud_consent', { provider, base_url: baseUrl });
/** The models a hosted provider lists, read with the key already stored for
 * it (the key itself never comes back). */
export const listCloudModels = (provider: string, baseUrl: string) =>
	call<CloudModelListing[]>('list_cloud_models', { provider, base_url: baseUrl });
/** The configured hosted model's allowance today; `unknown` rather than an error. */
export const cloudQuota = () => call<CloudQuota>('cloud_quota');

// ----------------------------------------------------------- Calibration

export const startCalibration = (
	request: CalibrationRequest,
	onEvent: (e: CalibrationEvent) => void
) => callStream<JobStarted, CalibrationEvent>('start_calibration', { ...request }, onEvent);
/** A reloaded window re-attaching to a running calibration. */
export const attachCalibration = (jobId: string, onEvent: (e: CalibrationEvent) => void) =>
	callStream<null, CalibrationEvent>('attach_job', { job_id: jobId }, onEvent);

// --------------------------------------------------------------- Updates

export const checkUpdate = (manual: boolean) => call<UpdateCheck>('check_update', { manual });
export const installUpdate = (onEvent: (e: InstallEvent) => void) =>
	callStream<JobStarted, InstallEvent>('install_update', {}, onEvent);
