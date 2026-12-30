<!--
	The consent screen before any page text goes to a hosted provider. One
	sentence names the recipient and its host; Agree records consent for
	that provider AT that endpoint (a different URL asks again), Cancel sends
	nothing. Cancel has the first focus: the safe choice is the default.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import { consentSentence } from '#lib/ai/providers.ts';

	type Props = {
		open: boolean;
		provider: string;
		baseUrl: string;
		busy?: boolean;
		onAccept: () => void;
		onCancel: () => void;
	};
	let { open, provider, baseUrl, busy = false, onAccept, onCancel }: Props = $props();
</script>

<Dialog {open} title="Send page text to a cloud provider?" onClose={onCancel} initialFocus=".cancel">
	<p class="lead">{consentSentence(provider, baseUrl)}</p>
	<p class="meta">
		Each found profile's page text is read by that provider's model, under its own terms and retention. Scanning itself is
		unchanged: the sites are still checked from this PC. You can withdraw this in Settings at any time.
	</p>
	{#snippet actions()}
		<button type="button" class="cancel" onclick={onCancel}>Cancel</button>
		<button type="button" class="primary" disabled={busy} onclick={onAccept}>{busy ? 'Saving…' : 'Agree'}</button>
	{/snippet}
</Dialog>

<style>
	.lead {
		margin: 0;
		color: var(--ink-1);
		font-weight: 600;
	}
	.meta {
		margin: var(--s-2) 0 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
