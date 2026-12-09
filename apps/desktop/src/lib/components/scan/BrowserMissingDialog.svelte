<!--
	Browser not installed (TAURI_UI_PLAN.md 3.2, scan.html): asked before a run
	that needs the browser. Nothing downloads from here: "Download the browser"
	goes to Settings → Stealth browser, where consent happens.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';

	type Props = { open: boolean; onClose: () => void; onFast: () => void; onDownload: () => void };
	let { open, onClose, onFast, onDownload }: Props = $props();
</script>

<Dialog {open} title="The stealth browser is not installed" {onClose} initialFocus="[data-initial]">
	<p class="ink2">
		The browser reads sites that build their page with scripts, like Instagram, and runs on this PC. It is a one-time download.
		Nothing downloads until you say so.
	</p>
	<p class="note">
		Fast mode doesn't wait for sites that build their page with scripts, like Instagram. Those look empty to it, so a real
		account can show as not found.
	</p>
	{#snippet actions()}
		<button type="button" class="ghost left" onclick={onClose}>Cancel</button>
		<button type="button" onclick={onFast}><Icon name="play" />Scan in fast mode this time</button>
		<button type="button" class="primary" data-initial="" onclick={onDownload}><Icon name="download" />Download the browser</button>
	{/snippet}
</Dialog>

<style>
	.ink2 {
		margin: 0;
		color: var(--ink-2);
	}
	.note {
		margin: var(--s-3) 0 0;
		padding-top: var(--s-3);
		border-top: 1px solid var(--line);
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.left {
		margin-right: auto;
	}
</style>
