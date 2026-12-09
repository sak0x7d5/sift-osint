<!--
	The diagnostics drawer (TAURI_UI_DESIGN.md 7.0, TAURI_UI_PLAN.md 3.11): a
	bottom drawer on Scan, opened by "Show diagnostics". Tabs: Model traces,
	Timings, Raw events, all monospace plain text. Copy diagnostics copies a
	redacted report: never extracted facts or page text (plan 6.6). Closed by
	default; Esc closes it (the Scan page owns that key so Esc closes this
	before it stops a run). Non-modal: the run stays usable behind it.
-->
<script lang="ts">
	import type { RunState } from '#lib/run/reducer.ts';
	import type { RunTrace } from '#lib/run/trace.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Tabs from '#lib/components/ui/Tabs.svelte';
	import { diagnosticsCopy, tabText, type DiagTab } from './diagnostics';
	import { copyText } from './copy';

	type Props = { open: boolean; runState: RunState; trace: RunTrace; appVersion: string | null; onClose: () => void };
	let { open, runState, trace, appVersion, onClose }: Props = $props();

	const prefix = uniquePrefix('diag');
	let tab: DiagTab = $state('traces');
	const TABS: { id: DiagTab; label: string }[] = $derived([
		{ id: 'traces', label: 'Model traces', ...(runState.traces.length > 0 ? { count: runState.traces.length } : {}) },
		{ id: 'timings', label: 'Timings' },
		{ id: 'raw', label: 'Raw events' }
	]);
	const index = $derived(TABS.findIndex((t) => t.id === tab));
	const text = $derived(open ? tabText(tab, runState, trace) : '');
</script>

{#if open}
	<section class="drawer" aria-labelledby={domId(prefix, 9)}>
		<div class="head">
			<h2 id={domId(prefix, 9)} class="label">Diagnostics</h2>
			<Tabs tabs={TABS} selected={tab} onSelect={(id) => (tab = id as DiagTab)} label="Diagnostics" idPrefix={prefix} />
			<span class="spacer"></span>
			<button type="button" class="sm" onclick={() => copyText(diagnosticsCopy(runState, trace, appVersion), 'diagnostics')}
				><Icon name="copy" />Copy diagnostics</button
			>
			<button type="button" class="ghost sm" aria-label="Close diagnostics" onclick={onClose}><Icon name="x" /></button>
		</div>
		<div class="body" role="tabpanel" aria-labelledby={domId(prefix, index)} tabindex="0">
			<pre>{text}</pre>
		</div>
	</section>
{/if}

<style>
	.drawer {
		position: sticky;
		bottom: calc(-1 * var(--s-5));
		z-index: 20;
		/* Pinned to the bottom of the screen even when the page is short. */
		margin: auto calc(-1 * var(--s-5)) calc(-1 * var(--s-5));
		display: flex;
		flex-direction: column;
		height: min(20rem, 45vh);
		background: var(--raise-1);
		border-top: 1px solid var(--line-strong);
		box-shadow: var(--shadow);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2) var(--s-4);
		padding: var(--s-2) var(--s-4);
		border-bottom: 1px solid var(--line);
	}
	h2 {
		margin: 0;
	}
	.spacer {
		flex: 1;
	}
	.body {
		flex: 1;
		min-height: 0;
		overflow: auto;
		padding: var(--s-3) var(--s-4);
	}
	pre {
		margin: 0;
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
		color: var(--ink-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	@media (max-width: 760px) {
		.drawer {
			bottom: calc(-1 * var(--s-4));
			margin: auto calc(-1 * var(--s-4)) calc(-1 * var(--s-4));
			height: 60vh;
		}
	}
</style>
