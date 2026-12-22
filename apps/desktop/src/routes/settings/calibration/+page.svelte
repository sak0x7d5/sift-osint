<!--
	Settings → Calibration (TAURI_UI_DESIGN.md 7.7, 11.2-4; plan 3.8). The
	stored calibrations (get_calibrations): a KPI strip of tiers, when it last
	ran, then the site table. Calibrate all / selected run a `calibration` job
	(start_calibration) in the one job slot: live progress, Stop (Esc), each
	site saved as it finishes, so a stop keeps them. A browser that is missing
	(or will not start) leaves the sites that need it not calibrated; they are
	named in the caution callout. The table is re-read when a run ends, and a
	window that reloads mid-run re-attaches to it. No calibrations stored is
	its own intentional state.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { untrack } from 'svelte';
	import { app } from '#lib/app-state.svelte.ts';
	import { attachCalibration, cancelJob, dataSource, getCalibrations, startCalibration, toAppError } from '#lib/api/client.ts';
	import type { AppError, CalibrationEvent, CalibrationRow } from '#lib/api/types.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import EmptyState from '#lib/components/ui/EmptyState.svelte';
	import KpiStrip from '#lib/components/ui/KpiStrip.svelte';
	import KpiCell from '#lib/components/ui/KpiCell.svelte';
	import KeyHint from '#lib/components/ui/KeyHint.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import SubPage from '#lib/components/settings/SubPage.svelte';
	import CalibrationTable from '#lib/components/settings/CalibrationTable.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plainDate, plural, relativeLabel } from '#lib/format.ts';
	import {
		ENGINE_REASON,
		IDLE_CALIBRATION,
		calibrationEndLine,
		calibrationTimeLine,
		calibrationStep,
		filterCalibrations,
		latestCalibration,
		namesLine,
		startingCalibration,
		tierCounts,
		type CalibrationRunState,
		type TierFilter
	} from '#lib/settings.ts';

	const p = uniquePrefix('calibration');
	const engine = dataSource('start_calibration') === 'engine';
	const canRun = $derived(engine && app.status?.capabilities.calibration === true);

	let rows = $state<CalibrationRow[] | null>(null);
	let loadError = $state<AppError | null>(null);
	let query = $state('');
	let tier = $state<TierFilter>('all');
	let ticked = $state<ReadonlySet<string>>(new Set());

	async function load() {
		loadError = null;
		try {
			rows = await getCalibrations();
		} catch (error) {
			loadError = toAppError(error);
		}
	}
	$effect(() => {
		void load();
	});

	const now = new Date();
	const counts = $derived(tierCounts(rows ?? []));
	const last = $derived(latestCalibration(rows ?? []));
	const shown = $derived(filterCalibrations(rows ?? [], query, tier));
	const tickedNames = $derived([...ticked]);
	const browserState = $derived(app.status?.browser?.state);
	const browserMissing = $derived(browserState === 'not_installed' || browserState === 'unsupported' || browserState === 'override_missing');
	const notCalibrated = $derived(Math.max(0, (app.status?.manifest.site_count ?? 0) - (rows?.length ?? 0)));

	function toggle(site: string) {
		const next = new Set(ticked);
		if (next.has(site)) next.delete(site);
		else next.add(site);
		ticked = next;
	}

	// ---- running

	let run = $state<CalibrationRunState>(IDLE_CALIBRATION);
	let announce = $state('');
	const running = $derived(run.running);
	/** Another job (a scan, a download) holds the one slot. */
	const otherJob = $derived(app.status?.active_job && app.status.active_job.kind !== 'calibration' ? app.status.active_job : null);
	const blockedReason = $derived(
		!canRun ? ENGINE_REASON : otherJob ? 'Something else is running. Calibrate after it finishes.' : null
	);
	// The sites the caution callout names: the last run's, else the ones the
	// stored rows say need the browser.
	const uncalibratedNames = $derived(
		run.notCalibrated.length > 0 ? run.notCalibrated : (rows ?? []).filter((r) => r.tier === 'browser').map((r) => r.site_name)
	);
	const showBrowserCaution = $derived(browserMissing || run.notCalibrated.length > 0);
	const cautionText = $derived(
		uncalibratedNames.length > 0
			? `Sites that need it cannot be checked, so they stay not calibrated, including ${namesLine(uncalibratedNames)}. A run still completes for the rest.`
			: 'Sites that need it cannot be checked, so they stay not calibrated. A run still completes for the rest.'
	);

	// The running line's clock: wall time from `started`, ticking once a second.
	// A window that re-attached mid-run without seeing `started` shows none.
	let startedWall = $state<number | null>(null);
	let wallNow = $state(Date.now());
	$effect(() => {
		if (!running) return;
		wallNow = Date.now();
		const timer = setInterval(() => {
			wallNow = Date.now();
		}, 1000);
		return () => clearInterval(timer);
	});
	const timeLine = $derived(
		calibrationTimeLine(run.saved, run.total, startedWall === null ? null : Math.max(0, wallNow - startedWall))
	);

	function onEvent(event: CalibrationEvent) {
		run = calibrationStep(run, event);
		if (event.type === 'started') {
			startedWall = Date.now();
			announce = `Calibrating ${plural(event.total, 'site')}.`;
		} else if (event.type === 'site') {
			const others = (rows ?? []).filter((r) => r.site_name !== event.row.site_name);
			rows = [...others, event.row].sort((a, b) => a.site_name.localeCompare(b.site_name));
		} else if (event.type === 'finished') {
			announce = calibrationEndLine(run) ?? '';
			ticked = new Set();
			// The stored table is the truth: re-read it, and the status (the slot is free).
			void load();
			void app.refreshStatus();
		}
	}

	async function start(sites?: string[]) {
		if (blockedReason || running) return;
		run = startingCalibration();
		startedWall = null;
		try {
			const started = await startCalibration(sites ? { sites } : {}, onEvent);
			if (run.jobId === null) run = { ...run, jobId: started.job_id };
		} catch (error) {
			// Refused before it started (busy, invalid input): no `finished` comes.
			const e = toAppError(error);
			run = { ...IDLE_CALIBRATION, outcome: 'failed', error: e };
			announce = calibrationEndLine(run) ?? e.message;
		}
	}

	// A window that reloaded mid-run picks the job up again.
	$effect(() => {
		const job = app.status?.active_job;
		if (!job || job.kind !== 'calibration') return;
		untrack(() => {
			if (run.running) return;
			run = startingCalibration(job.job_id);
			startedWall = null;
			attachCalibration(job.job_id, onEvent).catch(() => {
				run = IDLE_CALIBRATION;
				void app.refreshStatus();
			});
		});
	});

	function stop() {
		if (run.jobId) void cancelJob(run.jobId).catch(() => {});
	}

	function onKeydown(event: KeyboardEvent) {
		if (event.key === 'Escape' && running) {
			event.preventDefault();
			stop();
		}
	}
	const percent = $derived(run.total > 0 ? Math.min(100, Math.round((run.saved / run.total) * 100)) : 0);
	const endLine = $derived(calibrationEndLine(run));
</script>

<svelte:window onkeydown={onKeydown} />

<SubPage group="calibration" title="Calibration">
	<p class="lead">
		This checks, for each site, whether the fast method gives the same answer as the browser. It makes real requests to every site and takes
		several minutes.
	</p>
	<p class="visually-hidden" role="status">{announce}</p>

	{#if !running && run.outcome === 'failed'}
		<Callout tone="danger" title="Calibration could not run" text={run.error?.message ?? 'Something went wrong in the engine.'} />
	{:else if !running && endLine}
		<p class="meta">{endLine}</p>
	{/if}

	{#if showBrowserCaution && !running}
		<Callout tone="caution" title="The stealth browser is not available" text={cautionText}>
			{#if run.browserError?.detail}<span class="meta wrap-anywhere">{run.browserError.detail}</span>{/if}
			<div class="row"><button type="button" class="sm" onclick={() => void goto(to('/settings/browser'))}><Icon name="globe" />Set up the browser</button></div>
		</Callout>
	{/if}

	{#if loadError}
		<Callout tone="danger" title="Cannot read the calibrations" text={loadError.message}>
			{#snippet action()}<button type="button" onclick={load}>Retry</button>{/snippet}
		</Callout>
	{:else if rows === null}
		<Skeleton rows={6} label="Loading calibrations" />
	{:else if rows.length === 0 && !running}
		<EmptyState
			icon="radar"
			text="Never calibrated"
			note="Until sites are calibrated, Auto transport has no record of which sites need the browser. The run takes several minutes and can be stopped; whatever finishes is kept."
		>
			{#snippet action()}
				<button type="button" class="primary" disabled={blockedReason !== null} aria-describedby={blockedReason ? domId(p, 0) : undefined} onclick={() => start()}
					><Icon name="play" />Calibrate all</button
				>
				{#if blockedReason}<span class="reason" id={domId(p, 0)}>{blockedReason}</span>{/if}
			{/snippet}
		</EmptyState>
	{:else}
		{#if running}
			<div class="runbox">
				<div class="row">
					<strong>Calibrating</strong><span class="meta num"
						>{#if run.total > 0}{run.saved} of {plural(run.total, 'site')} saved{:else}Starting{/if}</span
					>{#if timeLine}<span class="meta num">{timeLine}</span>{/if}<span class="spacer"></span>
					<button type="button" onclick={stop} disabled={run.jobId === null}><Icon name="square" />Stop <KeyHint keys={['Esc']} /></button>
				</div>
				<div class="progress" role="progressbar" aria-label="Calibration progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent}>
					<svg viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true"
						><rect class="track" x="0" y="0" width="100" height="4" /><rect class="fill" x="0" y="0" width={percent} height="4" /></svg
					>
				</div>
				<p class="meta">Each site is saved as it finishes, so stopping keeps what is done. Sites plain HTTP cannot prove go to the browser last.</p>
			</div>
		{/if}

		<div class="stack">
			<KpiStrip label="Calibration by tier">
				<KpiCell label="HTTP" value={counts.http} />
				{#if browserMissing}
					<KpiCell label="Unverified" value={counts.unverified} />
					<KpiCell label="Not calibrated" value={notCalibrated} />
				{:else}
					<KpiCell label="Browser" value={counts.browser} />
					<KpiCell label="Unverified" value={counts.unverified} />
					{#if !running}<KpiCell label="Stale" value={counts.stale} icon="clock" />{/if}
				{/if}
			</KpiStrip>
			{#if last && !running}
				<p class="meta mono">
					Calibrated {relativeLabel(last, now)} ({plainDate(last, new Date(0))}) · stale means older than 14 days or the site's rule changed.
				</p>
			{/if}
		</div>

		{#if !running}
			<div class="row">
				<button type="button" class="primary" disabled={blockedReason !== null} aria-describedby={domId(p, 1)} onclick={() => start()}
					><Icon name="play" />Calibrate all</button
				>
				<button
					type="button"
					disabled={blockedReason !== null || ticked.size === 0}
					aria-describedby={domId(p, 1)}
					onclick={() => start(tickedNames)}>Calibrate selected{ticked.size > 0 ? ` (${ticked.size})` : ''}</button
				>
				<span class="reason wrap-anywhere" id={domId(p, 1)}
					>{#if blockedReason}{blockedReason}{:else if browserMissing}Browser sites will be skipped.{:else if ticked.size === 0}Tick rows to calibrate only those.{/if}
					{#if ticked.size > 0}Ticked rows: {tickedNames.join(', ')}.{/if}</span
				>
			</div>
		{/if}

		<div class="tools">
			<span class="search">
				<Icon name="search" />
				<label class="visually-hidden" for={domId(p, 2)}>Filter sites</label>
				<input id={domId(p, 2)} type="search" placeholder="Filter sites" data-filter bind:value={query} />
			</span>
			<label class="visually-hidden" for={domId(p, 3)}>Tier</label>
			<select id={domId(p, 3)} bind:value={tier}>
				<option value="all">All tiers</option>
				<option value="http">http</option>
				<option value="browser">browser</option>
				<option value="unverified">unverified</option>
			</select>
			{#if shown.length !== rows.length}<span class="meta">{plural(shown.length, 'site')} match</span>{/if}
		</div>

		<CalibrationTable rows={shown} {ticked} onToggle={toggle} {now} />
	{/if}
</SubPage>

<style>
	.lead {
		margin: 0;
		color: var(--ink-2);
		max-width: 62ch;
	}
	.meta,
	.reason {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.spacer {
		flex: 1;
	}
	.runbox {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		padding: var(--s-4);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: var(--raise-1);
	}
	.progress svg {
		display: block;
		width: 100%;
		height: 4px;
	}
	.progress .track {
		fill: var(--raise-2);
	}
	.progress .fill {
		fill: var(--primary);
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
		align-items: center;
	}
	.search {
		position: relative;
		display: inline-flex;
		align-items: center;
		flex: 1;
		min-width: 12rem;
		max-width: 20rem;
	}
	.search :global(.icon) {
		position: absolute;
		left: var(--s-2);
		color: var(--ink-2);
		pointer-events: none;
	}
	.search input {
		width: 100%;
		padding-left: 1.9rem;
	}
</style>
