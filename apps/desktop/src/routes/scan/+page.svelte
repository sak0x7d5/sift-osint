<!--
	Scan (TAURI_UI_DESIGN.md 7.3, 11; TAURI_UI_PLAN.md 3.2; scan.html).

	Idle: the username prompt with recent usernames, the switches, the run
	settings box. In the desktop app Scan runs a real scan (`plan_scan`, then
	`start_scan`, whose events feed the shared reducer); Stop / Esc is
	`cancel_job`. Without the engine (a plain browser) the commands answer
	`not_available_yet` and the screen says so. The recorded-event player
	stays as a labelled preview (palette + dev): same reducer, nothing fetched.

	When the browser fails to start or dies mid-scan, the engine carries on
	in fast mode and says so once (`browser_unavailable { fallback }`): a
	persistent caution banner names what failed and offers "Retry with
	browser" after the run (a resume with transport browser, which re-checks
	every fast-mode row that was not found).

	A failed run returns to the form with its error above it (browser blocked,
	scan failed); a completed, stopped or lost run keeps the run layout.

	With "Analyse with AI" on and a hosted model configured, one line before
	the run says what the provider allows today (`cloud_quota`): free
	requests left against the username's stored found count, or that a paid
	model spends credit. A warning, never a block. When a run's AI is
	deferred for `quota_exhausted`, a persistent "AI paused" banner offers
	Resume AI: `build_profile` with `analyse_pending`, which reads every page
	still waiting without fetching any site again. The banner is worded by
	the cause the engine reported (usage limit, no credit, a long wait);
	Resume AI is off while the scan runs (one job at a time) or while the
	allowance is known to be spent, sends no anchors on a hosted model (it
	cannot build an anchored profile), and the waiting count is read again
	from the database whenever a resume ends.
-->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { to, recordHref, routeUrl } from '#lib/route.ts';
	import { page } from '$app/state';
	import { app } from '#lib/app-state.svelte.ts';
	import {
		buildProfile,
		cancelJob,
		cloudQuota,
		cloudState,
		dataSource,
		grantCloudConsent,
		listCases,
		listSites,
		openExternal,
		planScan,
		toAppError
	} from '#lib/api/client.ts';
	import type {
		AnchorInput,
		AppError,
		CaseSummary,
		CloudQuota,
		ScanEvent,
		ScanPlan,
		ScanRequest,
		SiteInfo,
		TransportChoice
	} from '#lib/api/types.ts';
	import { pauseBanner, quotaLine, resumeAnchors } from '#lib/ai/quota.ts';
	import AiPausedBanner from '#lib/components/AiPausedBanner.svelte';
	import AnchorsDialog from '#lib/components/AnchorsDialog.svelte';
	import CloudConsentDialog from '#lib/components/settings/CloudConsentDialog.svelte';
	import type { StatusKind } from '#lib/api/status.ts';
	import { run } from '#lib/run/run.svelte.ts';
	import { rateSeries } from '#lib/run/trace.ts';
	import { runClock } from '#lib/run/clock.ts';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import KvLine from '#lib/components/ui/KvLine.svelte';
	import FindingsTable from '#lib/components/FindingsTable.svelte';
	import ScanForm from '#lib/components/scan/ScanForm.svelte';
	import RunHeader from '#lib/components/scan/RunHeader.svelte';
	import ResultHero from '#lib/components/scan/ResultHero.svelte';
	import Timeline from '#lib/components/scan/Timeline.svelte';
	import Scoreboard from '#lib/components/scan/Scoreboard.svelte';
	import SiteGrid from '#lib/components/scan/SiteGrid.svelte';
	import FoundFeed from '#lib/components/scan/FoundFeed.svelte';
	import AnalysisStrip from '#lib/components/scan/AnalysisStrip.svelte';
	import ActivityLog from '#lib/components/scan/ActivityLog.svelte';
	import ResumeDialog from '#lib/components/scan/ResumeDialog.svelte';
	import DetailsDialog from '#lib/components/scan/DetailsDialog.svelte';
	import BrowserMissingDialog from '#lib/components/scan/BrowserMissingDialog.svelte';
	import ReplayDialog from '#lib/components/scan/ReplayDialog.svelte';
	import DiagnosticsDrawer from '#lib/components/scan/DiagnosticsDrawer.svelte';
	import { replay } from '#lib/components/scan/replay.svelte.ts';
	import { diagnosticsDrawer } from '#lib/components/scan/drawer.svelte.ts';
	import { copyText } from '#lib/components/scan/copy.ts';
	import { buildGrid, type GridCell } from '#lib/components/scan/grid.ts';
	import {
		DEFAULT_VISIBLE,
		analysisView,
		announcement,
		configuredModel,
		fallbackView,
		foundCount,
		foundFeed,
		isFastMode,
		scanView,
		settingsLine,
		storedCase,
		timeline,
		timelineKv,
		toggleKind,
		type FeedRow
	} from '#lib/components/scan/scan.ts';

	// ------------------------------------------------------------ form state
	let username = $state('');
	// Off at every launch (a per-run choice, plan 3.2): never read from settings.
	let analyse = $state(false);
	// "Show diagnostics by default" is the saved setting (plan 3.4); the
	// drawer is closed unless it is on. The open state lives in a module
	// store so the palette can open it too.
	diagnosticsDrawer.seed(app.settings?.values.output.verbose ?? false);
	const diagnostics = $derived(diagnosticsDrawer.open);
	let emptyError = $state(false);
	let notice = $state<AppError | null>(null);
	let input: HTMLInputElement | undefined = $state();

	let cases = $state<CaseSummary[] | null>(null);
	let sites = $state<SiteInfo[] | null>(null);

	// -------------------------------------------------------------- dialogs
	type ResumeFor = { username: string; stored: number; total: number; pending: number | null; toCheck: number | null };
	let resumeFor = $state<ResumeFor | null>(null);
	let detailsOpen = $state(false);
	let browserMissingFor = $state<string | null>(null);
	// Anchors for the next run (design 7.10: on Scan the list lasts for that run).
	let anchors = $state<AnchorInput[]>([]);
	let anchorsOpen = $state(false);
	// A run held back by the cloud consent screen.
	let consentFor = $state<{ name: string; mode: ScanRequest['mode']; transport?: TransportChoice } | null>(null);
	let consentBusy = $state(false);

	// ------------------------------------------------------------ run state
	let visible: ReadonlySet<StatusKind> = $state(DEFAULT_VISIBLE);
	let showAll = $state(false);

	const s = $derived(run.state);
	const trace = $derived(run.trace);
	const view = $derived(scanView(s));
	const preview = $derived(run.source === 'recording');
	const scanCapable = $derived(app.status?.capabilities.scan ?? false);
	// A real scan: the engine answers start_scan (the desktop app).
	const live = dataSource('start_scan') === 'engine';
	const fallback = $derived(fallbackView(s));
	// The sites a scan checks: the site list, less NSFW sites unless the
	// settings include them (the manifest count alone counts those too).
	const siteCount = $derived.by(() => {
		const nsfw = app.settings?.values.scan.nsfw ?? false;
		if (sites) return sites.filter((x) => nsfw || !x.nsfw).length;
		return app.status?.manifest.site_count ?? null;
	});
	const model = $derived(configuredModel(app.status, app.settings));
	const settingsItems = $derived(settingsLine(app.settings, model));
	const siteListFailed = $derived(app.status?.manifest.state === 'failed');
	const fast = $derived(isFastMode(s));
	const steps = $derived(timeline(s, trace));
	const grid = $derived(
		buildGrid(sites, s.findings, {
			total: s.sites.total,
			nsfw: s.resolved?.nsfw.value ?? false,
			finished: s.status !== 'running'
		})
	);
	const feed = $derived(foundFeed(s.findings, trace));
	const foundTotal = $derived(foundCount(s.findings));
	const tableRows = $derived(s.findings.filter((f) => visible.has(f.kind)));
	const analysis = $derived(analysisView(s));
	const said = $derived(announcement(s));

	// ------------------------------------------------- the provider's allowance
	let quota = $state<CloudQuota | null>(null);
	const cloud = $derived(app.status?.ai.is_cloud ? (app.status.ai.provider ?? null) : null);

	async function loadQuota() {
		try {
			quota = await cloudQuota();
		} catch {
			quota = null; // Nothing to say; the scan never waits on this.
		}
	}

	// Asked when analysis is switched on with a hosted model, and again when a
	// run's AI pauses (is the allowance spent, and until when?).
	$effect(() => {
		if (!analyse || cloud === null) return;
		untrack(() => void loadQuota());
	});
	$effect(() => {
		if (!s.ai.quota_exhausted) return;
		untrack(() => void loadQuota());
	});

	const quotaNote = $derived.by(() => {
		if (!analyse || cloud === null) return null;
		const known = cases ? storedCase(cases, username) : null;
		return quotaLine(quota, { provider: cloud, found: known ? known.counts.found : null });
	});

	// --------------------------------------------------------- Resume AI
	type Cause = 'usage_limit' | 'no_credit' | 'long_wait';
	type Resuming = { job: string | null; scheduled: number; done: number; quota: boolean; cause: Cause | null };
	// A resume's progress, and what it left: null until one finishes.
	let resuming = $state<Resuming | null>(null);
	let resumed = $state<{ pending: number; paused: boolean; cause: Cause | null } | null>(null);

	const pausedBanner = $derived(
		s.status === 'idle'
			? null
			: pauseBanner(resumed ? resumed.paused : s.ai.quota_exhausted, resumed ? resumed.pending : analysis.pending, quota, {
					cause: resumed ? resumed.cause : s.ai.quota_cause,
					// One job at a time: a resume waits for the scan to end.
					running: s.status === 'running'
				})
	);
	const resumeProgress = $derived(
		resuming ? (resuming.scheduled === 0 ? 'Starting the model…' : `Reading waiting pages: ${resuming.done} of ${resuming.scheduled}`) : null
	);

	/** Pages still waiting for `name`, as the database says; null if unknown. */
	async function waitingPages(name: string): Promise<number | null> {
		try {
			const list = await listCases();
			cases = list;
			return storedCase(list, name)?.pending_analysis ?? null;
		} catch {
			return null;
		}
	}

	async function resumeEnded(name: string, r: Resuming, outcome: 'completed' | 'interrupted' | 'failed') {
		const before = resumed?.pending ?? analysis.pending;
		const counted = await waitingPages(name);
		const pending = counted ?? before;
		// Still paused when this resume hit the limit again, or when it did not
		// finish and pages are still waiting.
		const paused = r.quota || (outcome !== 'completed' && pending > 0);
		resumed = { pending, paused, cause: r.quota ? r.cause : (resumed?.cause ?? s.ai.quota_cause) };
		if (outcome === 'completed' && !r.quota) {
			toasts.show(
				'success',
				r.scheduled === 0 ? 'No pages were waiting.' : pending > 0 ? `AI resumed. ${pending} pages could not be read and still wait.` : 'AI resumed: the waiting pages were read.'
			);
		}
		void loadQuota();
		void app.refreshStatus();
	}

	function onResumeEvent(name: string, event: ScanEvent) {
		const r = resuming;
		if (!r) return;
		switch (event.type) {
			case 'ai_job_scheduled':
				resuming = { ...r, scheduled: r.scheduled + 1 };
				return;
			case 'ai_job_finished':
			case 'ai_job_failed':
				resuming = { ...r, done: r.done + 1 };
				return;
			case 'ai_job_deferred': {
				const hit = event.reason === 'quota_exhausted';
				resuming = { ...r, done: r.done + 1, quota: r.quota || hit, cause: r.cause ?? (hit ? (event.cause ?? null) : null) };
				return;
			}
			case 'run_finished':
				resuming = null;
				if (event.outcome === 'failed') {
					toasts.show('error', `AI did not resume: ${event.error?.message ?? 'the run failed'}`, event.error?.detail);
				}
				void resumeEnded(name, r, event.outcome);
				return;
		}
	}

	/** Read every page still waiting for this username (no site is fetched
	 * again). The run's anchors go along only for a model on this PC. */
	async function resumeAi() {
		const name = s.username;
		if (!name || resuming || run.running) return;
		resuming = { job: null, scheduled: 0, done: 0, quota: false, cause: null };
		try {
			const started = await buildProfile(
				{
					username: name,
					anchors: resumeAnchors(s.anchors, app.status?.ai.is_cloud ?? false),
					rebuild: false,
					analyse_pending: true,
					diagnostics
				},
				(event) => onResumeEvent(name, event)
			);
			if (resuming) resuming = { ...resuming, job: started.job_id };
		} catch (error) {
			resuming = null;
			const e = toAppError(error);
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'error', e.message, e.detail);
		}
	}

	function stopResume() {
		if (resuming?.job) void cancelJob(resuming.job).catch(() => {});
	}

	// The elapsed clock: on a live run it keeps moving between events (F9 in
	// the build notes); a recorded preview and an ended run keep the event clock.
	const clockTicking = $derived(run.source === 'live' && s.status === 'running');
	let wallNow = $state(Date.now());
	$effect(() => {
		if (!clockTicking) return;
		wallNow = Date.now();
		const timer = setInterval(() => {
			wallNow = Date.now();
		}, 1000);
		return () => clearInterval(timer);
	});
	const elapsed = $derived(runClock(s.last_at, run.lastEventWall, wallNow, clockTicking));

	const sitesElapsed = $derived(
		s.sites.started_at === null ? null : (s.sites.finished_at ?? s.last_at) - s.sites.started_at
	);
	const rate = $derived(sitesElapsed && sitesElapsed > 0 ? s.sites.live_completed / (sitesElapsed / 1000) : null);
	const spark = $derived(rateSeries(trace, s.sites.started_at, s.sites.finished_at ?? s.last_at));

	const failedBrowser = $derived(
		s.status === 'finished' && s.outcome === 'failed' && s.browser_unavailable?.fatal ? s.browser_unavailable : null
	);
	const failedOther = $derived(s.status === 'finished' && s.outcome === 'failed' && !failedBrowser);
	const browserStarts = $derived(
		trace.raw.filter((e) => e.type === 'browser_status' && e.state === 'starting').length
	);

	// ------------------------------------------------------------- loading
	async function loadCases() {
		try {
			cases = await listCases();
		} catch {
			cases = []; // The prompt still works; Library says why.
		}
	}

	async function loadSites() {
		try {
			sites = await listSites();
		} catch {
			sites = null; // The grid builds from results instead (doc 7.3).
		}
	}

	onMount(() => {
		// Settings are re-read on every arrival at Scan (plan 3.2).
		void app.refreshSettings();
		void loadCases();
		void loadSites();
	});

	// ?username= prefill + focus (other screens link here).
	const linked = $derived(routeUrl(page.url).searchParams.get('username'));
	$effect(() => {
		const name = linked;
		if (name === null) return;
		untrack(() => {
			if (!run.running && run.state.status !== 'idle') resetRun();
			username = name;
			queueMicrotask(() => input?.focus());
		});
	});

	// A live run that ended changed the database: the recent list and the
	// status (record counts) are read again.
	$effect(() => {
		if (s.status !== 'finished' || run.source !== 'live') return;
		untrack(() => {
			void loadCases();
			void app.refreshStatus();
		});
	});

	// A failed run returns to the form: keep the name it was for.
	$effect(() => {
		if (s.status !== 'finished' || s.outcome !== 'failed' || !s.username) return;
		const name = s.username;
		untrack(() => (username = name));
	});

	// --------------------------------------------------------------- actions
	function resetRun() {
		run.reset();
		resumed = null;
		visible = DEFAULT_VISIBLE;
		showAll = false;
	}

	function submit() {
		notice = null;
		const name = username.trim();
		if (name === '') {
			emptyError = true;
			input?.focus();
			return;
		}
		emptyError = false;
		if (run.running) return;
		if (live) {
			void beginOrAsk(name);
			return;
		}
		const known = cases ? storedCase(cases, name) : null;
		if (known) {
			openResumeFor(known);
			return;
		}
		const transport = app.settings?.values.scan.transport;
		if (app.status?.browser?.state === 'not_installed' && transport !== 'http') {
			browserMissingFor = name;
			return;
		}
		void begin(name, 'resume');
	}

	/** The engine's plan decides whether the resume dialog opens, and its
	 * numbers (`to_check` counts fast-mode rows a browser run re-checks). */
	async function planFor(name: string): Promise<ScanPlan | null> {
		if (!live) return null;
		try {
			return await planScan(name, analyse);
		} catch (error) {
			notice = toAppError(error);
			return null;
		}
	}

	async function openResumeFor(c: CaseSummary) {
		const plan = await planFor(c.username);
		if (live && plan === null) return;
		resumeFor = plan
			? { username: plan.username, stored: plan.stored, total: plan.total_sites, pending: plan.pending_analysis, toCheck: plan.to_check }
			: {
					username: c.username,
					stored: c.sites_checked,
					total: siteCount ?? c.sites_checked,
					pending: c.pending_analysis,
					toCheck: null
				};
	}

	/** Start a run. Without the engine this ends in `not_available_yet`,
	 * shown as it is. `transport` is a one-run override: "Scan in fast mode
	 * this time" (http) and "Retry with browser" (browser). */
	async function begin(name: string, mode: ScanRequest['mode'], transport?: TransportChoice) {
		resumeFor = null;
		browserMissingFor = null;
		if (run.running) return;
		if (s.status !== 'idle') resetRun();
		notice = null;
		try {
			// Plain browser: the mock's plan_scan says why there is no scan.
			if (!live) await planScan(name, analyse);
			// A cloud model reads page text only after its consent screen.
			if (live && analyse && !(await cloudConsented())) {
				consentFor = { name, mode, ...(transport ? { transport } : {}) };
				return;
			}
			const request: ScanRequest = {
				username: name,
				mode,
				analyse,
				// Anchors are only honoured with analysis; the list lasts for this run.
				anchors: analyse ? anchors : [],
				force_synthesis: false,
				diagnostics,
				...(transport ? { overrides: { transport } } : {})
			};
			await run.start(request);
		} catch (error) {
			resetRun();
			notice = toAppError(error);
		}
	}

	/** True unless the configured model is a cloud one with no consent on
	 * file for that provider at that endpoint. A failed check asks. */
	async function cloudConsented(): Promise<boolean> {
		const ai = app.status?.ai;
		if (!ai?.is_cloud || !ai.provider) return true;
		try {
			return (await cloudState(ai.provider, ai.base_url ?? '')).consented;
		} catch {
			return false;
		}
	}

	async function acceptConsent() {
		const ai = app.status?.ai;
		const pending = consentFor;
		if (!ai?.provider || !pending) return;
		consentBusy = true;
		try {
			await grantCloudConsent(ai.provider, ai.base_url ?? '');
			consentFor = null;
			void begin(pending.name, pending.mode, pending.transport);
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		} finally {
			consentBusy = false;
		}
	}

	/** A known username opens the resume dialog with the engine's numbers. */
	async function beginOrAsk(name: string) {
		const plan = await planFor(name);
		if (plan === null) return;
		if (plan.known) {
			resumeFor = { username: plan.username, stored: plan.stored, total: plan.total_sites, pending: plan.pending_analysis, toCheck: plan.to_check };
			return;
		}
		void begin(name, 'resume');
	}

	/** After a fast-mode fallback: resume with the browser, which re-checks
	 * every fast-mode row that was not found and keeps the rest. */
	function retryWithBrowser() {
		if (!s.username || run.running) return;
		void begin(s.username, 'resume', 'browser');
	}

	function stop() {
		if (run.running) run.stop();
	}

	function onToggle(kind: StatusKind) {
		const { next, refused } = toggleKind(visible, kind);
		if (refused) {
			toasts.show('warning', 'That is the only kind being shown. Turn another on first.');
			return;
		}
		visible = next;
	}

	async function open(url: string | null, what: string) {
		if (!url) {
			toasts.show('info', `No address for ${what}.`);
			return;
		}
		try {
			await openExternal(url);
		} catch (error) {
			const e = toAppError(error);
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'warning', e.message, e.detail);
		}
	}

	const openCell = (cell: GridCell) => open(cell.url, cell.name ?? 'that site');
	const openRow = (row: FeedRow) => open(row.url, row.site_name);

	function toRecord(name: string | null) {
		if (!name) return void goto(to('/library'));
		void goto(recordHref(name));
	}

	function scanAnother() {
		resetRun();
		username = '';
		queueMicrotask(() => input?.focus());
	}

	function resumeStopped() {
		if (!s.username) return;
		if (live) {
			void beginOrAsk(s.username);
			return;
		}
		resumeFor = { username: s.username, stored: s.sites.completed, total: s.sites.total, pending: null, toCheck: null };
	}

	function onKeydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || event.defaultPrevented) return;
		// The drawer closes first; only then does Esc stop a run.
		if (diagnostics) {
			event.preventDefault();
			diagnosticsDrawer.close();
			return;
		}
		if (run.running) {
			event.preventDefault();
			stop();
		}
	}

	// ------------------------------------------------------- details dialog
	const BLOCKED_WHY = [
		'Windows has a rule (Application Control) that only lets approved programs start. It refused to start the browser file that sift downloaded, so sift could not run it.',
		'Sift cannot change that rule, and you should not need to. You can scan in fast mode now, or ask whoever manages this PC to approve the browser file.'
	];
	const details = $derived.by(() => {
		if (failedBrowser) {
			const blocked = failedBrowser.reason === 'blocked';
			return {
				title: blocked ? 'Windows blocked the stealth browser' : 'The stealth browser did not start',
				why: blocked ? BLOCKED_WHY : [failedBrowser.error.message, 'You can scan in fast mode now, which needs no browser.'],
				raw: failedBrowser.error.detail ?? null
			};
		}
		return { title: 'Scan failed', why: [s.error?.message ?? 'The scan stopped with an error.'], raw: s.error?.detail ?? null };
	});

	const fastSentence = $derived(
		`Fast mode checks the same ${siteCount !== null ? `${siteCount} ` : ''}sites without the browser. It doesn't wait for sites that build their page with scripts, like Instagram, so a real account can show as not found.`
	);
</script>

<svelte:window onkeydown={onKeydown} />

<div class="scan">
	{#if view === 'idle'}
		<div class="page-h">
			<h1 class="screen-title">Scan</h1>
			<span class="meta">One username per run{siteCount !== null ? ` · ${siteCount} sites` : ''}</span>
		</div>

		{#if app.status?.ai.is_cloud}
			<div class="narrow">
				<Callout tone="danger" title="Your AI provider is a cloud service." text="Extracted page text is sent to it." />
			</div>
		{/if}

		{#if failedBrowser}
			<div class="narrow">
				<Callout
					tone="danger"
					alert
					title={failedBrowser.reason === 'blocked' ? 'Windows blocked the stealth browser' : 'The stealth browser did not start'}
				>
					<span class="ink2">
						The scan for <span class="wrap-anywhere">{s.username}</span> did not start.
						{failedBrowser.reason === 'blocked'
							? 'Windows would not let sift run the browser it downloaded.'
							: failedBrowser.error.message}
					</span>
					<span class="ink2">What was tried:</span>
					<ul class="tried">
						<li>
							Started the stealth browser. {failedBrowser.reason === 'blocked' ? 'Windows refused to run it.' : 'It did not start.'}
						</li>
						{#if browserStarts > 1}<li>Started it a second time. Same answer.</li>{/if}
					</ul>
					<span class="ink2">{fastSentence}</span>
					<div class="row">
						<button type="button" class="primary" onclick={() => s.username && begin(s.username, 'resume', 'http')}
							><Icon name="play" />Scan in fast mode</button
						>
						<button type="button" onclick={() => (detailsOpen = true)}><Icon name="info" />Details</button>
					</div>
				</Callout>
			</div>
		{:else if failedOther}
			<div class="narrow">
				<Callout tone="danger" alert title="Scan failed">
					<span class="ink2">
						{s.error?.message ?? 'The scan stopped with an error.'} Everything saved before the error is kept: {s.sites.completed}
						of {s.sites.total} results for <span class="wrap-anywhere">{s.username}</span>.
					</span>
					<details class="inline-details">
						<summary><Icon name="info" />Details</summary>
						<pre class="errblock">{s.error?.detail ?? 'No raw error was reported.'}</pre>
						<button
							type="button"
							class="sm"
							onclick={() => copyText(`Scan failed\n${s.error?.message ?? ''}\n\n${s.error?.detail ?? ''}`, 'details')}
							><Icon name="copy" />Copy details</button
						>
					</details>
					<div class="row">
						<button type="button" class="primary" onclick={() => s.username && begin(s.username, 'resume')}
							><Icon name="refresh-cw" />Try again</button
						>
						<button type="button" onclick={resumeStopped}>Scan again…</button>
					</div>
				</Callout>
			</div>
		{/if}

		<ScanForm
			bind:username
			bind:analyse
			bind:input
			{cases}
			{diagnostics}
			hasModel={model !== null}
			offReason={siteListFailed ? 'Scan is off until the site list loads.' : null}
			{emptyError}
			settings={settingsItems}
			onSubmit={submit}
			onPick={openResumeFor}
			onLibrary={() => goto(to('/library'))}
			onSetUpModel={() => goto(to('/settings/model'))}
			onChangeSettings={() => goto(to('/settings?group=scanning'))}
			onDiagnostics={(on) => (on ? diagnosticsDrawer.show() : diagnosticsDrawer.close())}
			anchorCount={anchors.length}
			onAnchors={() => (anchorsOpen = true)}
		>
			{#snippet extra()}
				{#if quotaNote}
					<p class="narrow quota-note" class:warn={quotaNote.tone === 'caution'}>
						<Icon name={quotaNote.tone === 'caution' ? 'alert-triangle' : 'info'} />
						<span>{quotaNote.text}</span>
					</p>
				{/if}
				{#if notice}
					<div class="narrow">
						{#if notice.code === 'not_available_yet'}
							<Callout title={live ? 'Not in this build yet' : 'Scanning needs the desktop app'} text={notice.message} />
						{:else}
							<Callout tone="caution" alert title={notice.message} text={notice.detail} />
						{/if}
					</div>
				{/if}
				{#if import.meta.env.DEV || !scanCapable || !live}
					<p class="preview-entry">
						<button type="button" class="link" onclick={() => replay.show()}>Play a recorded scan…</button>
						<span>Preview: replays a recording through the real reducer. Nothing is fetched or saved.</span>
					</p>
				{/if}
			{/snippet}
		</ScanForm>

		{#if siteListFailed}
			<section class="pane-danger" role="alert">
				<Icon name="octagon-alert" size={20} />
				<h2>The site list could not be loaded</h2>
				<p>
					The site list is bundled with sift and needs no network, so this usually means a damaged install. Reinstalling sift
					fixes it.
				</p>
				{#if app.status?.manifest.message}<pre class="errblock">{app.status.manifest.message}</pre>{/if}
				<button type="button" class="primary" onclick={() => app.refreshStatus()}><Icon name="refresh-cw" />Retry</button>
			</section>
		{/if}
	{:else}
		<!-- ============================ the run ============================ -->
		{#if s.status === 'lost'}
			<Callout tone="caution" title="This view lost track of the scan." text="Results saved so far are in the Library.">
				{#snippet action()}
					<button type="button" onclick={() => toRecord(s.username)}><Icon name="user" />Open record</button>
					<button type="button" class="ghost" onclick={scanAnother}>Scan another</button>
				{/snippet}
			</Callout>
		{/if}

		{#if s.status === 'finished' && s.outcome === 'completed'}
			<ResultHero
				username={s.username ?? ''}
				found={s.sites.counts.found}
				total={s.sites.total}
				elapsed={s.last_at}
				{preview}
				onLibrary={() => toRecord(s.username)}
				onAnother={scanAnother}
			/>
		{:else}
			<RunHeader
				username={s.username ?? ''}
				mode={s.status === 'running' ? 'running' : s.status === 'lost' ? 'lost' : 'stopped'}
				{elapsed}
				completed={s.sites.completed}
				total={s.sites.total}
				{rate}
				{spark}
				{fast}
				{preview}
				onStop={stop}
			>
				{#if s.status === 'finished' && s.outcome === 'interrupted'}
					<Callout
						title="Scan stopped. Partial results are saved."
						text="{s.sites.completed} of {s.sites.total} sites were checked. Resume checks the other {Math.max(
							0,
							s.sites.total - s.sites.completed
						)}."
					>
						{#snippet action()}
							<button type="button" class="primary" onclick={resumeStopped}><Icon name="play" />Resume</button>
							<button type="button" onclick={() => toRecord(s.username)}><Icon name="user" />Open record</button>
							<button type="button" class="ghost" onclick={scanAnother}>Scan another</button>
						{/snippet}
					</Callout>
				{/if}
			</RunHeader>
		{/if}

		{#if pausedBanner}
			<AiPausedBanner banner={pausedBanner} progress={resumeProgress} onResume={resumeAi} onStop={stopResume} />
		{/if}

		{#if fallback}
			<!-- Persistent and non-blocking: the scan goes on. Announced once by
			     the activity log's line, not by a live region here. -->
			<Callout tone="caution" title={fallback.why}>
				<span class="ink2">Continuing in fast mode. A browser re-scan will re-check these sites.</span>
				{#if fallback.count !== null && fallback.count > 0}
					<span class="ink2"
						>{fallback.count === 1 ? '1 site was' : `${fallback.count} sites were`} checked in fast mode because the browser failed.</span
					>
				{/if}
				{#snippet action()}
					{#if s.status !== 'running' && live}
						{#if fallback.needsSetup}
							<button type="button" class="primary" onclick={() => goto(to('/settings/browser'))}><Icon name="download" />Set up the browser</button>
						{/if}
						<button type="button" class:primary={!fallback.needsSetup} onclick={retryWithBrowser}
							><Icon name="refresh-cw" />Retry with browser</button
						>
					{/if}
				{/snippet}
			</Callout>
		{:else if fast}
			<Callout
				tone="caution"
				title="Fast mode"
				text="It doesn't wait for sites that build their page with scripts, like Instagram. Those look empty to it, so a real account can show as not found."
			/>
		{/if}

		{#if !fallback && s.status === 'finished' && s.transport_summary && s.transport_summary.escalation_failed > 0}
			<Callout
				tone="danger"
				title="The browser failed part-way through"
				text="{s.transport_summary
					.escalation_failed} sites that should have been re-checked in the browser kept their fast-mode answer."
			/>
		{/if}

		{#if s.status === 'finished' && s.outcome === 'completed'}
			<KvLine items={timelineKv(steps)} label="How long each step took" />
		{:else}
			<Timeline {steps} />
		{/if}

		<Scoreboard counts={s.sites.counts} {visible} {onToggle} />

		<!-- The summary strip is passed only when it has something to say: an
		     empty snippet still drew a bordered, empty band under the header. -->
		{#snippet transport()}
			{#if s.transport_summary}
				<p class="transport">
					<span><span class="n">{s.transport_summary.routed_http}</span> sites went over HTTP</span>
					<span><span class="n">{s.transport_summary.routed_browser}</span> needed the browser</span>
					<span><span class="n">{s.transport_summary.unverified}</span> could not be verified</span>
				</p>
			{/if}
		{/snippet}
		<SiteGrid model={grid} onOpen={openCell} summary={s.status === 'finished' && s.transport_summary ? transport : undefined} />

		<div class="split">
			<FoundFeed
				title={s.status === 'running'
					? 'Found so far'
					: s.outcome === 'interrupted' || s.status === 'lost'
						? 'Found before stopping'
						: 'Found'}
				rows={feed}
				total={foundTotal}
				{showAll}
				onShowAll={(on) => (showAll = on)}
				onOpen={openRow}
			>
				{#snippet table()}
					<FindingsTable rows={tableRows} />
				{/snippet}
			</FoundFeed>
			<aside class="side" aria-label="Analysis and activity">
				{#if s.analyse || s.ai.scheduled > 0}
					<AnalysisStrip view={analysis} finished={s.status !== 'running'} />
				{/if}
				<ActivityLog lines={s.activity} dropped={s.activity_dropped} />
			</aside>
		</div>
	{/if}

	<div class="visually-hidden" role="status" aria-live="polite" aria-atomic="true">{said}</div>

	<DiagnosticsDrawer
		open={diagnostics}
		runState={s}
		{trace}
		appVersion={app.status?.app_version ?? null}
		onClose={() => diagnosticsDrawer.close()}
	/>
</div>

<ResumeDialog
	open={resumeFor !== null}
	username={resumeFor?.username ?? ''}
	stored={resumeFor?.stored ?? 0}
	total={resumeFor?.total ?? 0}
	{analyse}
	pending={resumeFor?.pending ?? null}
	onClose={() => (resumeFor = null)}
	onView={() => {
		const name = resumeFor?.username ?? null;
		resumeFor = null;
		toRecord(name);
	}}
	toCheck={resumeFor?.toCheck ?? null}
	onCheckNew={() => resumeFor && begin(resumeFor.username, 'resume')}
	onAnalyse={() => resumeFor && begin(resumeFor.username, 'resume')}
	onRescan={() => resumeFor && begin(resumeFor.username, 'fresh')}
/>

<AnchorsDialog
	open={anchorsOpen}
	{anchors}
	scope="this scan"
	onDone={(next) => {
		anchors = next;
		anchorsOpen = false;
	}}
	onCancel={() => (anchorsOpen = false)}
/>

<CloudConsentDialog
	open={consentFor !== null}
	provider={app.status?.ai.provider ?? ''}
	baseUrl={app.status?.ai.base_url ?? ''}
	busy={consentBusy}
	onAccept={acceptConsent}
	onCancel={() => (consentFor = null)}
/>

<DetailsDialog open={detailsOpen} title={details.title} why={details.why} raw={details.raw} onClose={() => (detailsOpen = false)} />

<BrowserMissingDialog
	open={browserMissingFor !== null}
	onClose={() => (browserMissingFor = null)}
	onFast={() => browserMissingFor && begin(browserMissingFor, 'resume', 'http')}
	onDownload={() => {
		browserMissingFor = null;
		void goto(to('/settings/browser'));
	}}
/>

<ReplayDialog />

<style>
	.scan {
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
		min-width: 0;
		min-height: 100%;
	}
	.page-h {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--s-2) var(--s-4);
	}
	.page-h h1 {
		margin: 0;
	}
	.meta {
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.narrow {
		max-width: 48rem;
	}
	.quota-note {
		display: flex;
		align-items: flex-start;
		gap: var(--s-2);
		margin: 0;
		color: var(--ink-2);
	}
	.quota-note.warn {
		color: var(--warning);
	}
	.ink2 {
		color: var(--ink-2);
	}
	.tried {
		margin: 0;
		padding-left: var(--s-5);
		color: var(--ink-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
		margin-top: var(--s-2);
	}
	.inline-details summary {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		min-height: 1.75rem;
		cursor: pointer;
	}
	.inline-details button {
		margin-top: var(--s-2);
	}
	.errblock {
		margin: var(--s-2) 0 0;
		padding: var(--s-3);
		background: var(--bg);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
		color: var(--ink-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		text-align: left;
	}
	.preview-entry {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--s-1) var(--s-3);
		margin: 0;
		max-width: 48rem;
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
	.pane-danger {
		display: flex;
		flex-direction: column;
		align-items: center;
		text-align: center;
		gap: var(--s-3);
		max-width: 48rem;
		padding: var(--s-7) var(--s-4);
		background: var(--tint-danger);
		border: 1px solid color-mix(in srgb, var(--danger) 40%, var(--bg));
		border-radius: var(--r-2);
		color: var(--ink-2);
	}
	.pane-danger :global(.icon) {
		color: var(--danger);
	}
	.pane-danger h2 {
		margin: 0;
		color: var(--ink-1);
		font: 600 var(--t-screen) / 1.2 var(--font-cond);
		text-transform: none;
		letter-spacing: 0;
	}
	.pane-danger p {
		margin: 0;
		max-width: 52ch;
	}
	.transport {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-4);
		margin: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.n {
		color: var(--ink-1);
		font-weight: 600;
	}
	.split {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(16rem, 22rem);
		gap: var(--s-4);
		align-items: start;
	}
	.side {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-width: 0;
	}
	@media (max-width: 1200px) {
		.split {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
