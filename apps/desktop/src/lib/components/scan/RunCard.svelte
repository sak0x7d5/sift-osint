<!--
	The scan: one strip that says how it goes, and under it what it found
	(AccountList). The strip stays when the last site has answered: it stops, and
	offers what comes next. A stopped scan and one this window lost track of end
	the same way.

	The clock and the speed run by themselves (run.clock()); they never wait for
	the next answer, so a quiet stretch reads as quiet and not as frozen.
	The live region that announces the end is on the page, once.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import type { AccountState, SiteInfo } from '#lib/api/types.ts';
	import type { RunState } from '#lib/run/reducer.ts';
	import type { RunTrace } from '#lib/run/trace.ts';
	import { speedAt } from '#lib/run/speed.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import AccountList from './AccountList.svelte';
	import SpeedBar from './SpeedBar.svelte';
	import { accountCount } from './accounts';
	import { analysisView, clock } from './scan';
	import { averageSpeed, isChecking, siteTotal, waitingLine } from './live';

	type Props = {
		s: RunState;
		trace: RunTrace;
		/** The run clock now, in ms (`run.clock()`). */
		now: () => number;
		sites: readonly SiteInfo[] | null;
		/** The site list's own count, until the engine says how many. */
		expected: number | null;
		preview: boolean;
		/** Fetched without the browser, for this run only. */
		fast: boolean;
		/** Stop was pressed; the engine is closing down. */
		stopping: boolean;
		/** What the user said of an account, by its names in the site list. */
		markOf: (sites: readonly string[]) => AccountState | null;
		onMark: (sites: readonly string[], state: AccountState | null) => void;
		onStop: () => void;
		onResume: (() => void) | null;
		onRetry: ((sites: string[]) => void) | null;
		onCopy: (links: string[]) => void;
		onAnother: () => void;
		onOpen: (url: string, name: string) => void;
		/** Go to the profile's own screen, where one is built or read. */
		onProfile: () => void;
		/** Show the profile this scan builds, below the list. Null without one. */
		onLiveProfile: (() => void) | null;
	};

	let {
		s,
		trace,
		now,
		sites,
		expected,
		preview,
		fast,
		stopping,
		markOf,
		onMark,
		onStop,
		onResume,
		onRetry,
		onCopy,
		onAnother,
		onOpen,
		onProfile,
		onLiveProfile
	}: Props = $props();

	const running = $derived(s.status === 'running');
	const checking = $derived(isChecking(s));
	const stopped = $derived(s.status === 'finished' && s.outcome === 'interrupted');
	const total = $derived(siteTotal(s, expected));
	const done = $derived(s.sites.completed);
	const found = $derived(accountCount(s.findings));

	// The clock: read five times a second, so a second never looks long.
	let t = $state(0);
	onMount(() => {
		t = now();
		const timer = setInterval(() => (t = now()), 200);
		return () => clearInterval(timer);
	});
	const elapsed = $derived(running ? Math.max(t, s.last_at) : s.last_at);
	/** What the scan took: reading the pages afterwards is not part of it. */
	const took = $derived(clock(s.sites.finished_at ?? elapsed));
	// The speed at the last full second, so the number is steady enough to read.
	const speed = $derived(speedAt(trace.arrivals, Math.floor(elapsed / 1000) * 1000));
	const say = (n: number) => (n >= 9.95 ? String(Math.round(n)) : n.toFixed(1));
	const average = $derived(averageSpeed(s, elapsed));
	const pace = $derived(waitingLine(s, total) ?? `${say(speed)} a second · ${say(average)} on average`);

	const howFar = $derived(done < total ? `${done} of ${total} sites` : `${total} ${total === 1 ? 'site' : 'sites'}`);
	const ending = $derived.by(() => {
		if (stopped) return `Stopped at ${took} · ${howFar}`;
		return done < total || s.sites.live_completed === 0 ? howFar : `${howFar} in ${took}`;
	});
	const reading = $derived.by(() => {
		const { done: read, total: known, scheduled } = analysisView(s);
		const pages = known ?? scheduled;
		return pages > 0 ? `Profile: ${read} of ${pages} pages read` : 'See the profile so far';
	});
</script>

<div class="run">
	<section aria-label={checking ? 'Scan progress' : 'Scan result'}>
		<div class="row">
			<div class="who">
				<h1 class="wrap-anywhere">{s.username ?? ''}</h1>
				<p class="big" class:some={found > 0}>{checking || done > 0 ? `${found} ${found === 1 ? 'account' : 'accounts'}` : 'Nothing checked yet'}</p>
			</div>
			<div class="act">
				{#if running}
					<button type="button" disabled={stopping} onclick={onStop}><Icon name="square" />{stopping ? 'Stopping' : 'Stop'}</button>
				{:else}
					<button type="button" onclick={onAnother}><Icon name="radar" />New scan</button>
					{#if stopped && onResume}
						<button type="button" class="primary" onclick={onResume}><Icon name="play" />Resume</button>
					{:else if found > 0 && !preview}
						<button type="button" class="primary" onclick={onProfile}><Icon name="user" />{onLiveProfile ? 'Open profile' : 'Build profile'}</button>
					{/if}
				{/if}
			</div>
		</div>
		{#if checking || done > 0}
			<div
				class="graph"
				role="progressbar"
				aria-label="Sites checked"
				aria-valuemin="0"
				aria-valuemax={total}
				aria-valuenow={done}
				aria-valuetext="{done} of {total} sites checked"
			>
				<SpeedBar arrivals={trace.arrivals} {now} going={checking} restored={s.sites.restored} {total} />
			</div>
			<div class="under">
				{#if checking}
					<p>{done} of {total} sites · {clock(elapsed)}</p>
					<p>{pace}</p>
				{:else}
					<p>{ending}</p>
					{#if average > 0}<p>{say(average)} a second on average</p>{/if}
				{/if}
			</div>
		{/if}
		{#if preview}<p class="note">Preview of a recorded scan. Nothing is fetched or saved.</p>{/if}
		{#if fast}<p class="note fast"><Icon name="alert-triangle" />Fast mode: can miss accounts</p>{/if}
		{#if running && onLiveProfile}<p class="note"><button type="button" class="link" onclick={onLiveProfile}>{reading}</button></p>{/if}
	</section>

	{#if s.findings.length > 0}
		<AccountList findings={s.findings} {sites} {checking} {markOf} {onMark} {onOpen} {onCopy} {onRetry} />
	{/if}
</div>

<style>
	.run {
		container-type: inline-size;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--s-5);
	}
	section {
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-4) 20px;
	}
	p {
		margin: 0;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
	}
	.who {
		min-width: 0;
	}
	h1 {
		margin: 0;
		font: 400 var(--t-cell) / 1.3 var(--font-mono);
		color: var(--ink-2);
	}
	.big {
		font: 600 2.25rem / 1.15 var(--font-cond);
		font-variant-numeric: tabular-nums;
	}
	.big.some {
		color: var(--st-found);
	}
	.act {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
	}
	.graph {
		margin-top: var(--s-2);
	}
	.under {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: 0 var(--s-4);
		margin-top: var(--s-2);
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
	}
	.note {
		margin-top: var(--s-3);
		color: var(--ink-2);
	}
	.fast {
		display: flex;
		align-items: center;
		gap: var(--s-2);
	}
	.fast :global(.icon) {
		color: var(--caution);
	}
</style>
