<!--
	One KPI: a mono-caps label (with a status glyph or a quiet icon), the number
	alone, and its qualifier as a quiet line beneath ("of 700 sites · 1.3% hit
	rate"), never on the number's baseline.

	With `onToggle` the cell is a real filter button (`aria-pressed`). An absent
	count is never a button (the record has no absent rows, 7.2): a cell with
	status "absent" ignores `onToggle` and stays a plain count.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import type { StatusKind } from '#lib/api/status.ts';

	type Props = {
		label: string;
		value: number | string;
		qualifier?: string;
		status?: StatusKind;
		icon?: IconName;
		/** Found-style emphasis on the number (the hit count). */
		hit?: boolean;
		pressed?: boolean;
		onToggle?: () => void;
	};

	let { label, value, qualifier, status, icon, hit = false, pressed = false, onToggle }: Props = $props();

	const asButton = $derived(onToggle !== undefined && status !== 'absent');
</script>

{#snippet body()}
	<span class="k">
		{#if status}<span class="g" data-status={status}><Icon name={status} /></span>{:else if icon}<span class="ic"
				><Icon name={icon} /></span
			>{/if}
		<span>{label}</span>
	</span>
	<span class="v num">{value}</span>
	{#if qualifier}<span class="q">{qualifier}</span>{/if}
{/snippet}

{#if asButton}
	<button type="button" class="kpi filter" class:hit aria-pressed={pressed} onclick={() => onToggle?.()}>
		{@render body()}
	</button>
{:else}
	<div class="kpi" class:hit>{@render body()}</div>
{/if}

<style>
	.kpi {
		display: flex;
		flex-direction: column;
		align-items: stretch;
		justify-content: flex-start;
		gap: 0.35rem;
		padding: var(--s-3) var(--s-4);
		border-left: 1px solid var(--line);
		min-width: 0;
		text-align: left;
	}
	button.kpi {
		min-height: 0;
		background: transparent;
		border: 0;
		border-left: 1px solid var(--line);
		border-radius: 0;
		white-space: normal;
		font: inherit;
		color: inherit;
	}
	button.kpi:hover:not(:disabled) {
		background: var(--raise-2);
	}
	button.kpi[aria-pressed='true'] {
		background: var(--tint-accent);
		box-shadow: inset 0 -2px 0 var(--primary);
	}
	.k {
		display: flex;
		align-items: center;
		gap: 0.45rem;
		font: 500 var(--t-label) / 1 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.k :global(.icon) {
		width: 12px;
		height: 12px;
	}
	.g,
	.ic {
		display: inline-flex;
	}
	.ic {
		color: var(--ink-3);
	}
	.g[data-status='found'] {
		color: var(--st-found);
	}
	.g[data-status='absent'] {
		color: var(--st-absent);
	}
	.g[data-status='inconclusive'] {
		color: var(--st-inconclusive);
	}
	.g[data-status='blocked'] {
		color: var(--st-blocked);
	}
	.g[data-status='rejected'] {
		color: var(--st-rejected);
	}
	.v {
		font: 600 1.75rem / 1 var(--font-cond);
		color: var(--ink-1);
	}
	.hit .v {
		color: var(--st-found);
	}
	.q {
		font: 500 var(--t-meta) / 1.3 var(--font-mono);
		letter-spacing: 0.02em;
		color: var(--ink-2);
	}
</style>
