<!--
	The scan, in one card: who, how many accounts, how fast, how long, and under
	it the sites by kind with the accounts found (KindRows). Nothing moves away
	when the last site has answered: the line that says what the scan is doing
	becomes the result tabs, and the rows stay where they are. A stopped scan
	and one this window lost track of end the same way, saying what is missing.

	The clock and the speed run by themselves (run.clock()); they never wait for
	the next answer, so a quiet stretch reads as quiet and not as frozen.
	The live region that announces the end is on the page, once.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import type { SiteInfo } from '#lib/api/types.ts';
	import type { RunState } from '#lib/run/reducer.ts';
	import type { RunTrace } from '#lib/run/trace.ts';
	import { speedAt } from '#lib/run/speed.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '#lib/components/ui/Identicon.svelte';
	import SpeedGraph from './SpeedGraph.svelte';
	import KindRows from './KindRows.svelte';
	import RunResults from './RunResults.svelte';
	import { analysisView, clock } from './scan';
	import { isChecking, kindRows, secondsLeft, siteTotal, statusLine, tabRows } from './live';

	type Props = {
		s: RunState;
		trace: RunTrace;
		/** The run clock now, in ms (`run.clock()`). */
		now: () => number;
		sites: readonly SiteInfo[] | null;
		/** The site list's own count, until the engine says how many. */
		expected: number | null;
		preview: boolean;
		/** Fetched without the browser, by choice. */
		fast: boolean;
		/** Stop was pressed; the engine is closing down. */
		stopping: boolean;
		onStop: () => void;
		onResume: (() => void) | null;
		onRetry: ((sites: string[]) => void) | null;
		onCopy: (links: string[]) => void;
		onRecord: () => void;
		onAnother: () => void;
		onOpen: (url: string, name: string) => void;
	};

	let { s, trace, now, sites, expected, preview, fast, stopping, onStop, onResume, onRetry, onCopy, onRecord, onAnother, onOpen }: Props = $props();

	const running = $derived(s.status === 'running');
	const checking = $derived(isChecking(s));
	const stopped = $derived(s.status === 'finished' && s.outcome === 'interrupted');
	const total = $derived(siteTotal(s, expected));
	const done = $derived(s.sites.completed);
	const missing = $derived(Math.max(0, total - done));
	const c = $derived(s.sites.counts);
	const rows = $derived(kindRows(s, total, sites));
	const waiting = $derived(s.checks.filter((check) => check.state === 'waiting').length);
	const silent = $derived(c.inconclusive + c.blocked + c.rejected);
	const links = $derived(tabRows(s.findings, 'found').flatMap((f) => (f.url ? [f.url] : [])));

	// The clock: read five times a second, so a second never looks long.
	let t = $state(0);
	onMount(() => {
		t = now();
		const timer = setInterval(() => (t = now()), 200);
		return () => clearInterval(timer);
	});
	const elapsed = $derived(running ? Math.max(t, s.last_at) : s.last_at);
	// The speed at the last full second, so the number is steady enough to read.
	const speed = $derived(speedAt(trace.arrivals, Math.floor(elapsed / 1000) * 1000));
	const status = $derived(statusLine(s, total));
	const left = $derived(checking ? secondsLeft(s, total, elapsed) : null);

	const progress = $derived.by(() => {
		if (missing > 0 || total === 0) return `${done} of ${total} checked`;
		if (running && !checking) {
			if (s.phases.profile && s.phases.profile.landed_at === null) return 'sites done, building the profile';
			const { done: read, total: pages } = analysisView(s);
			return pages !== null && pages > 0 ? `sites done, ${read} of ${pages} pages read` : 'sites done, reading pages';
		}
		return `${total} ${total === 1 ? 'site' : 'sites'} checked`;
	});
</script>

<section class="card tick" aria-label={checking ? 'Scan progress' : 'Scan result'}>
	<header>
		<Identicon username={s.username ?? ''} size="md" />
		<h1 class="wrap-anywhere">{s.username ?? ''}</h1>
		<div class="actions">
			{#if !checking && links.length > 0}
				<button type="button" onclick={() => onCopy(links)}><Icon name="copy" />Copy links</button>
			{/if}
			{#if running}
				<button type="button" disabled={stopping} onclick={onStop}
					><Icon name="square" />{stopping ? 'Stopping' : 'Stop'}{#if !stopping}<kbd>Esc</kbd>{/if}</button
				>
			{:else}
				<button type="button" onclick={onAnother}><Icon name="radar" />New scan</button>
				<button type="button" class:primary={!(stopped && onResume)} onclick={onRecord}><Icon name="folder" />Open record</button>
				{#if stopped && onResume}
					<button type="button" class="primary" onclick={onResume}><Icon name="play" />Resume</button>
				{/if}
			{/if}
		</div>
	</header>
	{#if preview}
		<p class="note">Preview of a recorded scan. Nothing is fetched or saved.</p>
	{/if}
	{#if fast}
		<p class="note">
			<Icon name="alert-triangle" /><span
				><b>Fast mode.</b> It doesn't wait for sites that build their page with scripts, like Instagram. Those look empty to it, so a real account
				can show as not found.</span
			>
		</p>
	{/if}
	{#if stopped}
		<p class="note">
			{#if done === 0}Stopped before any site was checked.
			{:else if missing > 0}Stopped. What was checked is saved; Resume checks the other {missing}.
			{:else}Stopped after every site was checked. The results are saved.{/if}
		</p>
	{/if}

	<div class="score">
		<p class="big" class:zero={c.found === 0}><b>{c.found}</b> found</p>
		{#if checking}
			<div class="read speed">
				<SpeedGraph arrivals={trace.arrivals} {now} from={s.sites.started_at ?? 0} />
				<p><b>{speed >= 9.95 ? Math.round(speed) : speed.toFixed(1)}</b> sites a second</p>
			</div>
		{/if}
		<p class="read"><b>{clock(elapsed)}</b> {progress}</p>
	</div>

	{#if checking}
		<progress max={Math.max(1, total)} value={done} aria-label="Sites checked" aria-valuetext="{done} of {total} sites checked, {c.found} found"></progress>
		<div class="doing">
			<p>
				<span class="sq" data-k="running"></span>{status}
				{#if left !== null}<span class="left">{left} {left === 1 ? 'second' : 'seconds'} left to answer</span>{/if}
			</p>
			<ul>
				{#if waiting > 0}<li><span class="sq" data-k="waiting"></span>{waiting} to ask again</li>{/if}
				<li><span class="sq" data-k="absent"></span>{c.absent} not there</li>
				<li><span class="sq" data-k="inconclusive"></span>{silent} no answer</li>
				{#if s.sites.restored > 0}<li>{s.sites.restored} from earlier scans</li>{/if}
			</ul>
		</div>
		<KindRows {rows} now={elapsed} {onOpen} />
	{:else}
		<RunResults {rows} findings={s.findings} {sites} {onOpen} {onRetry} />
	{/if}
</section>

<style>
	.card {
		container-type: inline-size;
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: 14px var(--s-4) var(--s-3);
	}
	header {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2) var(--s-3);
	}
	h1 {
		flex: 1 1 10rem;
		min-width: 0;
		font: 500 1.25rem / 1.2 var(--font-mono);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
	}
	.note {
		margin: var(--s-2) 0 0;
		color: var(--ink-2);
	}
	.note :global(.icon) {
		margin-right: 7px;
		vertical-align: -2px;
		color: var(--caution);
	}
	.note b {
		font-weight: 500;
		color: var(--ink-1);
	}
	.score {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--s-1) var(--s-6);
		margin: var(--s-3) 0;
	}
	p {
		margin: 0;
	}
	.big {
		flex: 1 1 auto;
		font: 600 var(--t-hero) / 1 var(--font-cond);
		color: var(--st-found);
		white-space: nowrap;
	}
	.big.zero {
		color: var(--ink-2);
	}
	.big b {
		font-weight: inherit;
		font-variant-numeric: tabular-nums;
	}
	.read {
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.read b {
		margin-right: 2px;
		font: 600 1.5rem / 1 var(--font-cond);
		color: var(--ink-1);
	}
	.speed {
		display: flex;
		align-items: baseline;
		gap: var(--s-3);
	}
	/* The number changes width every second; its words stay put. */
	.speed b {
		display: inline-block;
		min-width: 1.9rem;
		text-align: right;
	}
	progress {
		display: block;
		width: 100%;
		height: 3px;
		border: 0;
		appearance: none;
		background: var(--line);
	}
	progress::-webkit-progress-bar {
		background: var(--line);
	}
	progress::-webkit-progress-value {
		background: var(--ink-2);
	}
	progress::-moz-progress-bar {
		background: var(--ink-2);
	}
	/* As high as the result tabs that replace it, so the rows stay in place. */
	.doing {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-1) var(--s-5);
		min-height: 2.5rem;
		margin-bottom: var(--s-3);
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
	}
	.doing p,
	.doing li {
		display: inline-flex;
		align-items: center;
		gap: 7px;
	}
	.doing p {
		color: var(--ink-1);
	}
	.doing .left {
		color: var(--ink-2);
	}
	.doing ul {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) 20px;
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.doing .sq {
		width: 8px;
		height: 8px;
	}
</style>
