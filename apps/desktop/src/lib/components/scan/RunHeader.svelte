<!--
	The run header (TAURI_UI_DESIGN.md 7.3): who, elapsed, checked n / total,
	the run rate with its sparkline, and Stop (Esc). The same panel says
	"Stopped" after a stop and "Lost track" after a gap in the events. A run
	replayed from a recording says so in one quiet line.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '#lib/components/ui/Identicon.svelte';
	import KvLine, { type KvItem } from '#lib/components/ui/KvLine.svelte';
	import Sparkline from '#lib/components/ui/Sparkline.svelte';
	import ProgressBar from './ProgressBar.svelte';
	import { clock } from './scan';

	type Props = {
		username: string;
		mode: 'running' | 'stopped' | 'lost';
		elapsed: number;
		completed: number;
		total: number;
		rate: number | null;
		spark: readonly number[];
		fast: boolean;
		preview: boolean;
		onStop: () => void;
		children?: Snippet;
	};

	let { username, mode, elapsed, completed, total, rate, spark, fast, preview, onStop, children }: Props = $props();

	const items: KvItem[] = $derived.by(() => {
		const list: KvItem[] = [{ key: 'Elapsed', value: clock(elapsed) }];
		if (mode === 'running') {
			list.push({ key: 'Checked', value: `${completed} / ${total}` });
			list.push({ key: 'Rate', value: rate === null ? '–' : `${rate.toFixed(1)} sites/s` });
		}
		if (mode !== 'running' && fast) list.push({ key: 'Mode', value: 'fast' });
		return list;
	});

	const kindLabel = $derived(mode === 'running' ? 'Scanning · username' : mode === 'stopped' ? 'Stopped · username' : 'Lost track · username');
</script>

<section class="run-h" aria-label={mode === 'running' ? 'Scan progress' : 'Scan stopped'}>
	<div class="run-top">
		<div class="who">
			<Identicon {username} size="lg" />
			<div class="names">
				<span class="label">{kindLabel}</span>
				<h2 class="title wrap-anywhere">{username}</h2>
			</div>
		</div>
		<KvLine {items} label="Run" />
		{#if mode === 'running' && spark.length > 1}
			<span class="spark-wrap"><Sparkline values={spark} label="Sites checked per interval" /></span>
		{/if}
		{#if mode === 'running'}
			<button type="button" class="danger" onclick={onStop}><Icon name="square" />Stop <kbd>Esc</kbd></button>
		{/if}
	</div>
	{#if mode !== 'lost'}
		<ProgressBar value={completed} max={total} label="Sites checked" />
	{/if}
	{#if preview}
		<p class="preview">Preview of a recorded scan. Nothing is fetched or saved.</p>
	{/if}
	{#if children}{@render children()}{/if}
</section>

<style>
	.run-h {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		padding: var(--s-4);
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.run-top {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3) var(--s-5);
	}
	.who {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		min-width: 0;
		flex: 1 1 14rem;
	}
	.names {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		min-width: 0;
	}
	.title {
		margin: 0;
		font: 600 1.5rem / 1.15 var(--font-mono);
		/* The username's case is data: no caps from the h2 base style. */
		text-transform: none;
		letter-spacing: 0;
		color: var(--ink-1);
	}
	.spark-wrap {
		display: inline-flex;
	}
	.preview {
		margin: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	@media (max-width: 760px) {
		.spark-wrap {
			display: none;
		}
	}
</style>
