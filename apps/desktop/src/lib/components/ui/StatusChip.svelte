<!--
	StatusChip (TAURI_UI_DESIGN.md 5.6): status glyph + word, optional count.
	Shape first, colour second, word always: `iconOnly` hides the word visually
	but keeps it for screen readers. Quiet absent: least ink for absent, most
	for found. `stored` marks a row kept from an earlier scan.
-->
<script lang="ts" module>
	import type { StatusKind } from '#lib/api/status.ts';

	export type ChipKind = StatusKind | 'stored';
</script>

<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import { STATUS_META } from '#lib/api/status.ts';

	type Props = { kind: ChipKind; count?: number; iconOnly?: boolean };
	let { kind, count, iconOnly = false }: Props = $props();

	const word = $derived(kind === 'stored' ? 'stored' : STATUS_META[kind].word);
	const icon: IconName = $derived(kind === 'stored' ? 'database' : kind);
</script>

<span class="chip" data-status={kind}>
	<span class="g"><Icon name={icon} /></span>
	{#if count !== undefined}<span class="n num">{count}</span>{/if}
	{#if iconOnly}<span class="visually-hidden">{word}</span>{:else}<span class="w">{word}</span>{/if}
</span>

<style>
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 0.375rem;
		white-space: nowrap;
	}
	.g {
		display: inline-flex;
	}
	.g :global(.icon) {
		width: 0.75rem;
		height: 0.75rem;
	}
	.w,
	.n {
		color: var(--ink-1);
	}
	.n {
		font-weight: 600;
	}
	[data-status='found'] .g {
		color: var(--st-found);
	}
	[data-status='found'] .w {
		font-weight: 600;
	}
	[data-status='absent'] .g,
	[data-status='absent'] .w,
	[data-status='rejected'] .w,
	[data-status='stored'] .g,
	[data-status='stored'] .w {
		color: var(--st-absent);
	}
	[data-status='inconclusive'] .g {
		color: var(--st-inconclusive);
	}
	[data-status='blocked'] .g {
		color: var(--st-blocked);
	}
	[data-status='rejected'] .g {
		color: var(--st-rejected);
	}
</style>
