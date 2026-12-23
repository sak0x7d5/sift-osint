<!--
	The scan, in one card: who, how many accounts, how fast, how long. While
	sites are being checked the strip and the live board are under it; once they
	are done those fold away and the results take their place. A stopped scan
	and one this window lost track of end the same way, saying what is missing.

	The clock and the speed run by themselves (run.clock()); they never wait for
	the next answer, so a quiet stretch reads as quiet and not as frozen.
	The live region that announces the end is on the page, once.
-->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import type { SiteInfo } from '#lib/api/types.ts';
	import type { RunState } from '#lib/run/reducer.ts';
	import type { RunTrace } from '#lib/run/trace.ts';
	import { speedAt } from '#lib/run/speed.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '#lib/components/ui/Identicon.svelte';
	import SpeedGraph from './SpeedGraph.svelte';
	import SiteStrip from './SiteStrip.svelte';
	import LiveBoard from './LiveBoard.svelte';
	import RunResults from './RunResults.svelte';
	import { clock } from './scan';
	import { isChecking, secondsLeft, siteTotal, sitesDone, squares, statusLine, tabRows } from './live';

	type Props = {
		s: RunState;
		trace: RunTrace;
		/** The run clock now, in ms (`run.clock()`). */
		now: () => number;
		sites: readonly SiteInfo[] | null;
		/** The site list's own count, until the engine says how many. */
		expected: number | null;
		preview: boolean;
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

	let { s, trace, now, sites, expected, preview, stopping, onStop, onResume, onRetry, onCopy, onRecord, onAnother, onOpen }: Props = $props();

	const running = $derived(s.status === 'running');
	const checking = $derived(isChecking(s));
	const stopped = $derived(s.status === 'finished' && s.outcome === 'interrupted');
	const total = $derived(siteTotal(s, expected));
	const done = $derived(s.sites.completed);
	const missing = $derived(Math.max(0, total - done));
	const c = $derived(s.sites.counts);
	// The strip stays until it has folded away, then it is gone for good.
	let folded = $state(untrack(() => !isChecking(s)));
	$effect(() => {
		if (checking) {
			folded = false;
			return;
		}
		const timer = setTimeout(() => (folded = true), 450);
		return () => clearTimeout(timer);
	});
	const cells = $derived(folded ? [] : squares(s, total));
	const waiting = $derived(s.checks.filter((check) => check.state === 'waiting').length);
	const links = $derived(tabRows(s.findings, 'found').flatMap((f) => (f.url ? [f.url] : [])));

	// The clock: read five times a second, so a second never looks long.
	let t = $state(0);
	onMount(() => {
		t = now();
		const timer = setInterval(() => (t = now()), 200);
		return () => clearInterval(timer);
	});
	const elapsed = $derived(running ? Math.max(t, s.last_at) : s.last_at);
	const from = $derived(s.sites.started_at ?? 0);
	const end = $derived(s.sites.finished_at ?? s.last_at);
	// Live: the speed at the last full second, so the number is steady enough
	// to read. Afterwards: the mean over the time the sites took.
	const speed = $derived(
		checking ? speedAt(trace.arrivals, Math.floor(elapsed / 1000) * 1000) : s.sites.live_completed / Math.max(1, (end - from) / 1000)
	);
	// A scan with nothing to fetch has no speed.
	const timed = $derived(checking || s.sites.live_completed > 0);
	const status = $derived(statusLine(s, total));
	const left = $derived(checking ? secondsLeft(s, total, elapsed) : null);

	/** The site pointed at, on the strip or on the board: lit in both. */
	let hot = $state<number | null>(null);

	const progress = $derived.by(() => {
		if (missing > 0 || total === 0) return `${done} of ${total} checked`;
		if (running && !checking) return 'sites done, reading pages';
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
	{#if stopped}
		<p class="note">
			{#if done === 0}Stopped before any site was checked.
			{:else if missing > 0}Stopped. What was checked is saved; Resume checks the other {missing}.
			{:else}Stopped after every site was checked. The results are saved.{/if}
		</p>
	{/if}

	<div class="score">
		<p class="big" class:zero={c.found === 0}>{#key c.found}<b>{c.found}</b>{/key} found</p>
		{#if timed}
			<div class="graph"><SpeedGraph arrivals={trace.arrivals} {now} {from} {end} moving={checking} /></div>
			<p class="read speed">
				<b>{speed >= 9.95 ? Math.round(speed) : speed.toFixed(1)}</b><span>sites a second{checking ? '' : ', on average'}</span>
			</p>
		{/if}
		<p class="read" class:last={!timed}><b>{clock(elapsed)}</b><span>{progress}</span></p>
	</div>

	<div class="fold" class:shut={!checking}>
		<div>
			{#if !folded}
				<SiteStrip squares={cells} checks={s.checks} {done} found={c.found} {hot} onHot={(i) => (hot = i)} {onOpen} />
				<ul class="key">
					<li><span class="sq" data-k="found"></span>Found</li>
					{#if waiting > 0}<li><span class="sq" data-k="waiting"></span><b>{waiting}</b>to check again</li>{/if}
					<li><span class="sq" data-k="inconclusive"></span><b>{c.inconclusive}</b>unclear</li>
					<li><span class="sq" data-k="blocked"></span><b>{c.blocked}</b>blocked</li>
					<li><span class="sq" data-k="absent"></span><b>{c.absent}</b>not there</li>
					{#if s.sites.restored > 0}<li><b>{s.sites.restored}</b>from earlier scans</li>{/if}
				</ul>
				<LiveBoard checks={s.checks} board={s.board} {status} {left} now={elapsed} {hot} onHot={(i) => (hot = i)} />
			{/if}
		</div>
	</div>
	{#if !checking}
		<RunResults findings={s.findings} {sites} {onOpen} {onRetry} />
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
	.score {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--s-2) 28px;
		margin: 10px 0 14px;
	}
	.score p {
		margin: 0;
	}
	.big {
		font: 600 clamp(3rem, 6vw, 4.25rem) / 0.95 var(--font-cond);
		letter-spacing: -0.01em;
		color: var(--st-found);
		white-space: nowrap;
	}
	.big.zero {
		color: var(--ink-2);
	}
	.big b {
		display: inline-block;
		font-weight: inherit;
		font-variant-numeric: tabular-nums;
		animation: count 320ms var(--ease);
	}
	@keyframes count {
		from {
			transform: translateY(0.12em);
			filter: brightness(1.7);
		}
	}
	.graph {
		flex: 1 1 160px;
		min-width: 0;
		max-width: 420px;
		margin-left: auto;
	}
	.read {
		display: flex;
		flex-direction: column;
		gap: 5px;
		padding-bottom: 1px;
	}
	.read.last {
		margin-left: auto;
	}
	.read b {
		font: 600 2.5rem / 0.95 var(--font-cond);
		color: var(--ink-1);
		font-variant-numeric: tabular-nums;
	}
	.read span {
		font: 400 var(--t-body) / 1.2 var(--font-sans);
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.speed {
		min-width: 104px;
		margin-left: calc(-1 * var(--s-3));
	}
	/* Narrow: the found number gets a row of its own, so speed and time stay
	   side by side. */
	@container (max-width: 700px) {
		.big {
			flex-basis: 100%;
		}
		.graph {
			flex-basis: 60px;
			max-width: none;
			margin-left: 0;
		}
		.read.last {
			margin-left: 0;
		}
	}
	@container (max-width: 420px) {
		.graph {
			flex-basis: 100%;
		}
		.speed {
			margin-left: 0;
		}
	}
	.fold {
		display: grid;
		grid-template-rows: 1fr;
		transition:
			grid-template-rows 420ms var(--ease),
			opacity 260ms var(--ease);
	}
	/* Room for the glow of the squares, which the fold would clip. */
	.fold > div {
		min-height: 0;
		overflow: hidden;
		margin: -6px;
		padding: 6px;
	}
	.fold.shut {
		grid-template-rows: 0fr;
		opacity: 0;
	}
	.fold.shut > div {
		padding-block: 0;
		margin-block: 0;
	}
	.key {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) 20px;
		list-style: none;
		margin: var(--s-3) 0 0;
		padding: 0;
		font: 400 var(--t-dense) / 1.3 var(--font-sans);
		color: var(--ink-2);
	}
	.key li {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.key b {
		color: var(--ink-1);
		font-weight: 500;
		font-variant-numeric: tabular-nums;
	}
</style>
