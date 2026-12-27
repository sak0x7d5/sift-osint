<!--
	A new version is out: installed and available version, and a button that
	opens its download page in the browser (through openExternal, never an href
	built from data). The app does not download or install anything itself.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import KvLine from '#lib/components/ui/KvLine.svelte';
	import type { UpdateCheck } from '#lib/api/types.ts';

	type Props = {
		open: boolean;
		check: UpdateCheck | null;
		/** A scan or another job is running, which closing the app would end. */
		busy?: boolean;
		onDownload: () => void;
		onClose: () => void;
	};

	let { open, check, busy = false, onDownload, onClose }: Props = $props();
</script>

<Dialog {open} title="A new version is out" {onClose} initialFocus=".not-now">
	<KvLine
		label="Versions"
		items={[
			{ key: 'Installed', value: check?.current ?? 'unknown' },
			{ key: 'Available', value: check?.latest ?? 'unknown' }
		]}
	/>
	<p>
		The page with what changed and the installer opens in your browser. Close sift-osint before you run the installer.
		Your scans and settings are kept.
	</p>
	{#if busy}<p class="muted">Something is still running here. Let it finish first, or stop it.</p>{/if}
	{#snippet actions()}
		<button type="button" class="not-now" onclick={onClose}>Not now</button>
		<button type="button" class="primary" disabled={!check?.notes_url} onclick={onDownload}
			><Icon name="arrow-up-right" />Open the download page</button
		>
	{/snippet}
</Dialog>
