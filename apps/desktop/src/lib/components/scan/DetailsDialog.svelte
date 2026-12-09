<!--
	Details (TAURI_UI_DESIGN.md 7.10): the plain explanation first, the raw
	error in a mono block, Copy details and Close. The raw text is the
	engine's error: shown as text, copied as text.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import { copyText } from './copy';

	type Props = { open: boolean; title: string; why: readonly string[]; raw: string | null; onClose: () => void };
	let { open, title, why, raw, onClose }: Props = $props();

	const copy = () => copyText([title, '', ...why, '', raw ?? 'No raw error.'].join('\n'), 'details');
</script>

<Dialog {open} {title} {onClose} initialFocus="[data-initial]">
	<div class="why">
		{#each why as line, i (i)}<p>{line}</p>{/each}
	</div>
	<pre class="errblock">{raw ?? 'No raw error was reported.'}</pre>
	{#snippet actions()}
		<button type="button" onclick={copy}><Icon name="copy" />Copy details</button>
		<button type="button" class="primary" data-initial="" onclick={onClose}>Close</button>
	{/snippet}
</Dialog>

<style>
	.why {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		color: var(--ink-2);
	}
	.why p {
		margin: 0;
	}
	.errblock {
		margin: var(--s-3) 0 0;
		padding: var(--s-3);
		background: var(--bg);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
		color: var(--ink-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		max-height: 16rem;
		overflow: auto;
	}
</style>
