<!--
	KPI strip (TAURI_UI_DESIGN.md 11.3): numbers once, hairline-separated.
	Children are KpiCell components. Stacks to two columns under 760px.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	let { label, children }: { label: string; children: Snippet } = $props();
</script>

<div class="kpis" role="group" aria-label={label}>
	{@render children()}
</div>

<style>
	.kpis {
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: minmax(0, 1fr);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: color-mix(in srgb, var(--surface) 92%, transparent);
	}
	.kpis > :global(.kpi:first-child) {
		border-left: 0;
	}
	@media (max-width: 760px) {
		.kpis {
			grid-auto-flow: row;
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.kpis > :global(.kpi:nth-child(odd)) {
			border-left: 0;
		}
		.kpis > :global(.kpi:nth-child(n + 3)) {
			border-top: 1px solid var(--line);
		}
	}
</style>
