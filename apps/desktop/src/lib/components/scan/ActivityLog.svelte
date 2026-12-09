<!--
	Activity (TAURI_UI_DESIGN.md 7.3, TAURI_UI_PLAN.md 3.2): collapsed to a
	one-line counter, expanding to the warnings and errors (the reducer keeps
	the last 1,000). Lines are engine text about scanned sites: text only.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { ActivityLine } from '#lib/run/reducer.ts';
	import { plural } from '#lib/format.ts';

	let { lines, dropped }: { lines: readonly ActivityLine[]; dropped: number } = $props();

	const errors = $derived(lines.filter((l) => l.level === 'error').length);
	const warnings = $derived(lines.length - errors);
	const counter = $derived.by(() => {
		const parts: string[] = [];
		if (errors > 0) parts.push(plural(errors, 'error'));
		if (warnings > 0) parts.push(plural(warnings, 'warning'));
		return parts.length > 0 ? parts.join(' · ') : 'nothing to report';
	});
</script>

<details class="notes">
	<summary><Icon name="alert-triangle" />Activity · {counter}</summary>
	<ul>
		{#if dropped > 0}<li class="quiet">… {dropped} earlier lines not shown</li>{/if}
		{#each lines as line (line.id)}
			<li data-level={line.level}>
				<span class="lvl">{line.level === 'error' ? 'error' : 'warning'}</span>
				<span class="wrap-anywhere">{line.text}</span>
				{#if line.hint}<span class="quiet wrap-anywhere">{line.hint}</span>{/if}
			</li>
		{:else}
			<li class="quiet">Nothing to report. Problems appear here.</li>
		{/each}
	</ul>
</details>

<style>
	.notes {
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	summary {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-height: 2.25rem;
		padding: 0 var(--s-3);
		cursor: pointer;
		font: 500 var(--t-label) / 1.2 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
		color: var(--ink-2);
	}
	summary :global(.icon) {
		color: var(--caution);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: var(--s-2) var(--s-3) var(--s-3);
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		max-height: 16rem;
		overflow: auto;
		border-top: 1px solid var(--line);
		font-size: var(--t-meta);
	}
	li {
		display: flex;
		flex-wrap: wrap;
		gap: 0.2rem 0.6rem;
		min-width: 0;
	}
	.lvl {
		flex: none;
		font: 500 var(--t-label) / 1.6 var(--font-mono);
		text-transform: uppercase;
		letter-spacing: 0.08em;
		color: var(--caution);
	}
	li[data-level='error'] .lvl {
		color: var(--danger);
	}
	.quiet {
		color: var(--ink-2);
	}
</style>
