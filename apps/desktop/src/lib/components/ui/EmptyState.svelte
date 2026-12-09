<!--
	EmptyState (TAURI_UI_DESIGN.md 5.6): an icon, one line of what goes here,
	one action. Replaces Placeholder. `note` is an optional quieter second
	line (e.g. which version a feature arrives in); keep it to one sentence.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';

	type Props = { icon?: IconName; text: string; note?: string; action?: Snippet };
	let { icon = 'info', text, note, action }: Props = $props();
</script>

<div class="empty">
	<span class="i"><Icon name={icon} size={20} /></span>
	<p class="text wrap-anywhere">{text}</p>
	{#if note}<p class="note wrap-anywhere">{note}</p>{/if}
	{#if action}<div class="act">{@render action()}</div>{/if}
</div>

<style>
	.empty {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--s-2);
		padding: var(--s-5);
		border: 1px dashed var(--line-strong);
		border-radius: var(--r-2);
		max-width: 40rem;
	}
	.i {
		display: inline-flex;
		color: var(--ink-2);
	}
	p {
		margin: 0;
	}
	.text {
		color: var(--ink-1);
	}
	.note {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.act {
		margin-top: var(--s-2);
		display: flex;
		gap: var(--s-2);
	}
</style>
