<!--
	The analysis strip (TAURI_UI_DESIGN.md 7.3, TAURI_UI_PLAN.md 4.7): pages
	read / scheduled (open-ended until scheduling closes: "more may come"), the
	page being read, and with facts · no facts · pending. Shown only when the
	run analyses. Site names are data: text only.
-->
<script lang="ts">
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import ProgressBar from './ProgressBar.svelte';
	import type { AnalysisView } from './scan';

	let { view, finished }: { view: AnalysisView; finished: boolean } = $props();
	const prefix = uniquePrefix('ana');
</script>

<section class="ana" aria-labelledby={domId(prefix, 0)}>
	<div class="row">
		<Icon name="cpu" />
		<h2 id={domId(prefix, 0)} class="label">Analysis</h2>
		<span class="spacer"></span>
		<span class="meta num"
			>{view.total !== null ? `${view.done} of ${view.total} pages` : `${view.done} read · more may come`}</span
		>
	</div>
	{#if !finished && view.total !== null && view.total > 0}
		<ProgressBar value={view.done} max={view.total} label="Pages analysed" />
	{/if}
	{#if !finished && view.current}
		<p class="meta">Reading <span class="em wrap-anywhere">{view.current}</span></p>
	{/if}
	<p class="tot">
		<span><span class="n">{view.withFacts}</span> with facts</span>
		<span><span class="n">{view.noFacts}</span> no facts</span>
		<span><span class="n">{view.pending}</span> pending</span>
	</p>
	{#if finished && view.pending > 0}
		<p class="meta">
			{view.pending === 1 ? '1 page is' : `${view.pending} pages are`} waiting for analysis. They stay saved and can be retried.
		</p>
	{/if}
</section>

<style>
	.ana {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		padding: var(--s-3) var(--s-4);
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		color: var(--ink-2);
	}
	h2 {
		margin: 0;
	}
	.spacer {
		flex: 1;
	}
	.meta {
		margin: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.em {
		color: var(--ink-1);
		font-weight: 500;
	}
	.tot {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-4);
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.n {
		color: var(--ink-1);
		font-weight: 600;
		font-variant-numeric: tabular-nums;
	}
</style>
