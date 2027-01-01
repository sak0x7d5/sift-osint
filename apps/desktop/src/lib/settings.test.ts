import { describe, expect, it } from 'vitest';
import type { CalibrationRow, SettingsValues } from './api/types';
import {
	DEFAULT_DENSITY,
	IDLE_CALIBRATION,
	calibrationEndLine,
	calibrationTimeLine,
	calibrationStep,
	namesLine,
	startingCalibration,
	ageDays,
	applyPatch,
	browserViewFrom,
	bytesLabel,
	changedKeys,
	dirtyGroups,
	draftFrom,
	filterCalibrations,
	initialInstall,
	installStep,
	latestCalibration,
	parseGroup,
	patchFor,
	progressLabel,
	reasonInfo,
	resetLabel,
	resolveDensity,
	staleness,
	themeTone,
	tierCounts,
	transportFor,
	unsavedLabel,
	changeCount,
	urlProblem,
	valueLabel,
	welcomeSummary,
	withValue
} from './settings';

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
const STORED: SettingsValues = { ...structuredClone(DEFAULTS), ai: null };

describe('groups and density', () => {
	it('falls back to scanning for an unknown group', () => {
		expect(parseGroup('appearance')).toBe('appearance');
		expect(parseGroup('nope')).toBe('scanning');
		expect(parseGroup(null)).toBe('scanning');
	});
	it('defaults density to comfortable', () => {
		expect(DEFAULT_DENSITY).toBe('comfortable');
		expect(resolveDensity('compact')).toBe('compact');
		expect(resolveDensity('huge')).toBe('comfortable');
	});
	it('names solarized-light the only light theme', () => {
		expect(themeTone('solarized-light')).toBe('Light');
		expect(themeTone('nord')).toBe('Dark');
	});
});

describe('the draft', () => {
	const saved = draftFrom(STORED, DEFAULTS);
	it('fills a missing AI section from the defaults', () => {
		expect(saved['ai.base_url']).toBe('http://127.0.0.1:8080');
		expect(saved['ai.model']).toBe('');
	});
	it('counts changes and builds a patch of only those keys', () => {
		let draft = withValue(saved, 'scan.concurrency', 50);
		draft = withValue(draft, 'output.theme', 'nord');
		draft = withValue(draft, 'scan.proxy', '   ');
		expect(changedKeys(draft, saved)).toEqual(['scan.concurrency', 'output.theme']);
		expect(patchFor(draft, saved)).toEqual({ 'scan.concurrency': 50, 'output.theme': 'nord' });
		expect([...dirtyGroups(changedKeys(draft, saved))].sort()).toEqual(['appearance', 'scanning']);
		expect(unsavedLabel(2)).toBe('2 unsaved changes');
		expect(unsavedLabel(1)).toBe('1 unsaved change');
	});
	it('saves an AI choice whole, and counts another provider as one change', () => {
		const cloud = withValue(
			withValue(withValue(saved, 'ai.provider', 'gemini'), 'ai.model', 'gemini-2.5-flash'),
			'ai.base_url',
			'https://generativelanguage.googleapis.com/v1beta/openai'
		);
		expect(changeCount(changedKeys(cloud, saved))).toBe(1);
		expect(changeCount(changedKeys(withValue(cloud, 'scan.nsfw', true), saved))).toBe(2);
		expect(patchFor(cloud, saved)).toEqual({
			'ai.provider': 'gemini',
			'ai.model': 'gemini-2.5-flash',
			'ai.base_url': 'https://generativelanguage.googleapis.com/v1beta/openai',
			'ai.api_key_env': null,
			'ai.requests_per_minute': null
		});
		// The first model on this PC: the file has no [ai] yet, so the address it
		// shares with the default is written too.
		const local = withValue(saved, 'ai.model', 'qwen3');
		expect(changeCount(changedKeys(local, saved))).toBe(1);
		expect(patchFor(local, saved)).toEqual({ 'ai.provider': 'llamacpp', 'ai.model': 'qwen3', 'ai.base_url': 'http://127.0.0.1:8080' });
	});
	it('applies a patch without touching other keys, creating [ai] from defaults', () => {
		const next = applyPatch(STORED, DEFAULTS, { 'ai.temperature': 0.3, 'scan.nsfw': true });
		expect(next.ai?.temperature).toBe(0.3);
		expect(next.ai?.base_url).toBe('http://127.0.0.1:8080');
		expect(next.scan.nsfw).toBe(true);
		expect(next.scan.concurrency).toBe(30);
		expect(STORED.ai).toBeNull();
	});
	it('says values the way rows do', () => {
		expect(valueLabel('scan.timeout', 60)).toBe('60 s');
		expect(valueLabel('scan.transport', 'http')).toBe('Fast mode');
		expect(valueLabel('scan.proxy', null)).toBe('none');
		expect(valueLabel('ai.model', '')).toBe('not set');
		expect(valueLabel('ai.temperature', 0.1)).toBe('0.1');
		expect(resetLabel('scan.concurrency', 30)).toBe('Reset sites at a time to default (30)');
	});
	it('validates addresses', () => {
		expect(urlProblem('', { optional: true })).toBeNull();
		expect(urlProblem('', { optional: false })).not.toBeNull();
		expect(urlProblem('http://127.0.0.1:3128', { optional: true })).toBeNull();
		expect(urlProblem('socks5://127.0.0.1:1080', { optional: true })).toBeNull();
		expect(urlProblem('javascript:alert(1)', { optional: true })).not.toBeNull();
		expect(urlProblem('127.0.0.1:8080', { optional: false })).not.toBeNull();
	});
});

const row = (site: string, tier: CalibrationRow['tier'], at: string | null, stale = false, reason: string | null = null): CalibrationRow => ({
	site_name: site,
	tier,
	reason,
	detail: null,
	known_user: null,
	calibrated_at: at,
	stale
});

describe('calibration', () => {
	const now = new Date('2026-11-18T12:00:00Z');
	const rows = [
		row('GitHub', 'http', '2026-11-15T10:00:00Z'),
		row('Reddit', 'browser', '2026-11-10T10:00:00Z'),
		row('Mastodon', 'unverified', '2026-10-29T10:00:00Z', true, 'network_error')
	];
	it('counts tiers and stale rows', () => {
		expect(tierCounts(rows)).toEqual({ http: 1, browser: 1, unverified: 1, stale: 1 });
		expect(latestCalibration(rows)).toBe('2026-11-15T10:00:00Z');
		expect(latestCalibration([])).toBeNull();
	});
	it('judges staleness in days', () => {
		expect(ageDays('2026-11-15T10:00:00Z', now)).toBe(3);
		expect(staleness(rows[0]!, now).head).toBe('Fresh · stale in 11 days');
		expect(staleness(rows[2]!, now).head).toBe('Stale · 6 days over');
	});
	it('filters by name and tier', () => {
		expect(filterCalibrations(rows, 'git', 'all').map((r) => r.site_name)).toEqual(['GitHub']);
		expect(filterCalibrations(rows, '', 'unverified').map((r) => r.site_name)).toEqual(['Mastodon']);
	});
	it('explains reasons, and shows an unknown code as words', () => {
		expect(reasonInfo('network_error')?.label).toBe('network error');
		expect(reasonInfo('new_thing')).toEqual({ label: 'new thing', text: '' });
		expect(reasonInfo(null)).toBeNull();
	});
});

describe('stealth browser', () => {
	it('maps the status, unknown when absent', () => {
		expect(browserViewFrom(undefined)).toBe('unknown');
		expect(browserViewFrom('override_missing')).toBe('override_missing');
	});
	it('walks an install through its events', () => {
		let s = initialInstall('not_installed');
		s = installStep(s, { type: 'started', job_id: 'j1', version: '146', total_bytes: 562_000_000 });
		s = installStep(s, { type: 'progress', downloaded_bytes: 231_000_000, total_bytes: null });
		expect(s.view).toBe('downloading');
		expect(progressLabel(s.downloaded, s.total).text).toBe('231 MB of 562 MB · 41%');
		s = installStep(s, { type: 'verifying' });
		expect(s.view).toBe('verifying');
		const failed = installStep(s, {
			type: 'finished',
			outcome: 'failed',
			error: { code: 'browser_verification_failed', message: 'x' }
		});
		expect(failed.view).toBe('verification_failed');
		expect(installStep(s, { type: 'finished', outcome: 'cancelled' }).view).toBe('cancelled');
		expect(installStep(s, { type: 'finished', outcome: 'installed' }).view).toBe('installed');
	});
	it('writes sizes', () => {
		expect(bytesLabel(562_000_000)).toBe('562 MB');
		expect(bytesLabel(1_400_000_000)).toBe('1.4 GB');
		expect(bytesLabel(null)).toBe('unknown size');
	});
});

describe('welcome', () => {
	it('saves http only for fast mode', () => {
		expect(transportFor('fast')).toBe('http');
		expect(transportFor('later')).toBe('auto');
	});
	it('summarises the choices', () => {
		const lines = welcomeSummary('fast', 'none');
		expect(lines[0]?.title).toBe('Fetching: fast mode for now');
		expect(lines[0]?.noBrowserTag).toBe(true);
		expect(lines[1]?.title).toBe('AI: none for now');
	});
});

describe('a calibration run', () => {
	it('folds its events: started, saved sites, an unavailable browser, finished', () => {
		let run = startingCalibration();
		expect(run.running).toBe(true);
		run = calibrationStep(run, { type: 'started', job_id: 'calibration-1', total: 3 });
		expect(run).toMatchObject({ jobId: 'calibration-1', total: 3, saved: 0 });
		const row: CalibrationRow = {
			site_name: 'GitLab',
			tier: 'http',
			reason: null,
			detail: null,
			known_user: 'x',
			calibrated_at: '2026-11-23T10:00:00+00:00',
			stale: false
		};
		run = calibrationStep(run, { type: 'site', row });
		run = calibrationStep(run, {
			type: 'browser_status',
			state: 'unavailable',
			error: { code: 'browser_not_installed', message: 'The stealth browser could not be started' }
		});
		expect(run.browserError?.code).toBe('browser_not_installed');
		run = calibrationStep(run, {
			type: 'finished',
			outcome: 'completed',
			tiers: { http: 1, browser: 0, unverified: 0, not_calibrated: 2 },
			not_calibrated_sites: ['Reddit', 'Steam']
		});
		expect(run).toMatchObject({ running: false, outcome: 'completed', saved: 1, notCalibrated: ['Reddit', 'Steam'] });
		expect(calibrationEndLine(run)).toBe('Calibration finished. 1 site was saved.');
	});

	it('says how many were saved when stopped', () => {
		let run = calibrationStep(startingCalibration('j'), { type: 'started', job_id: 'j', total: 9 });
		for (const site_name of ['A', 'B']) {
			run = calibrationStep(run, {
				type: 'site',
				row: { site_name, tier: 'unverified', reason: 'blocked', detail: null, known_user: null, calibrated_at: null, stale: false }
			});
		}
		run = calibrationStep(run, {
			type: 'finished',
			outcome: 'interrupted',
			tiers: { http: 0, browser: 0, unverified: 2, not_calibrated: 0 },
			not_calibrated_sites: []
		});
		expect(calibrationEndLine(run)).toBe('Calibration stopped. 2 sites were saved.');
		expect(calibrationEndLine(IDLE_CALIBRATION)).toBeNull();
	});

	it('shows the elapsed time, and an estimate only once there is a pace', () => {
		expect(calibrationTimeLine(0, 680, null)).toBeNull();
		expect(calibrationTimeLine(0, 680, 4_000)).toBe('4s elapsed');
		// 60 of 680 saved is under a tenth: no estimate yet.
		expect(calibrationTimeLine(60, 680, 60_000)).toBe('1m00s elapsed');
		// 100 sites in 2 minutes: 580 left at that pace is 11.6 minutes, rounded up.
		expect(calibrationTimeLine(100, 680, 120_000)).toBe('2m00s elapsed · about 12 minutes left');
		expect(calibrationTimeLine(18, 20, 36_000)).toBe('36s elapsed · under a minute left');
		expect(calibrationTimeLine(20, 20, 40_000)).toBe('40s elapsed');
		// A small run still waits for 5 sites.
		expect(calibrationTimeLine(4, 20, 8_000)).toBe('8s elapsed');
	});

	it('names a few sites, then counts the rest', () => {
		expect(namesLine([])).toBe('');
		expect(namesLine(['Reddit'])).toBe('Reddit');
		expect(namesLine(['Reddit', 'Steam', 'Duolingo', 'SoundCloud'])).toBe('Reddit, Steam, Duolingo and SoundCloud');
		expect(namesLine(['a', 'b', 'c', 'd', 'e', 'f'])).toBe('a, b, c, d and 2 more');
	});
});