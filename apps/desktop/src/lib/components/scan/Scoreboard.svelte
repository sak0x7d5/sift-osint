<!--
	The scoreboard (TAURI_UI_DESIGN.md 11.3, scan.html): a KPI strip whose
	cells are the Findings filter. Found is pressed by default; the last
	pressed kind cannot be unpressed (the caller enforces it and says so);
	absent is a plain, quiet count, never a filter.
-->
<script lang="ts">
	import type { ScanCounts } from '#lib/api/types.ts';
	import { STATUS_META, type StatusKind } from '#lib/api/status.ts';
	import KpiStrip from '#lib/components/ui/KpiStrip.svelte';
	import KpiCell from '#lib/components/ui/KpiCell.svelte';
	import { FILTER_KINDS } from './scan';

	type Props = { counts: ScanCounts; visible: ReadonlySet<StatusKind>; onToggle: (kind: StatusKind) => void };
	let { counts, visible, onToggle }: Props = $props();

	const word = (kind: StatusKind) => STATUS_META[kind].word.replace(/^./, (c) => c.toUpperCase());
</script>

<div class="board">
<KpiStrip label="Show findings of these kinds">
	{#each FILTER_KINDS as kind (kind)}
		<KpiCell
			label={word(kind)}
			value={counts[kind]}
			status={kind}
			hit={kind === 'found'}
			pressed={visible.has(kind)}
			onToggle={() => onToggle(kind)}
		/>
	{/each}
	<KpiCell label="Absent" value={counts.absent} status="absent" />
</KpiStrip>
</div>

<style>
	/* Quiet absent (11.2-5): the least ink on the least interesting count. */
	.board :global(.kpi:last-child .v) {
		color: var(--ink-2);
		font-weight: 500;
	}
</style>
