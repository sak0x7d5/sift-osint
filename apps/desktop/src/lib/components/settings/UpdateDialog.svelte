<!--
	Update available (TAURI_UI_DESIGN.md 7.10, TAURI_UI_PLAN.md 3.9): installed
	and available version, the release notes link, Not now / Update. Nothing
	installs without Update. While a scan runs, Update is disabled with
	"Finish or stop the scan first"; after the download, "Restart to finish
	updating". The notes link opens through openExternal (a button, never an
	href built from data).
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import KvLine from '#lib/components/ui/KvLine.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import type { UpdateCheck } from '#lib/api/types.ts';

	type Props = {
		open: boolean;
		check: UpdateCheck | null;
		scanning?: boolean;
		phase?: 'idle' | 'downloading' | 'ready';
		onNotes?: () => void;
		onUpdate: () => void;
		onRestart?: () => void;
		onClose: () => void;
	};

	let { open, check, scanning = false, phase = 'idle', onNotes, onUpdate, onRestart, onClose }: Props = $props();
	const p = uniquePrefix('update');
</script>

<Dialog {open} title="Update available" {onClose} initialFocus=".not-now">
	<KvLine
		label="Versions"
		items={[
			{ key: 'Installed', value: check?.current ?? 'unknown' },
			{ key: 'Available', value: check?.latest ?? 'unknown' }
		]}
	/>
	{#if check?.notes_url && onNotes}
		<p><button type="button" class="link" onclick={onNotes}>Release notes</button> <span class="muted">Opens in your browser</span></p>
	{/if}
	{#if phase === 'downloading'}
		<p role="status">Downloading the update…</p>
	{:else if phase === 'ready'}
		<p role="status">Restart to finish updating. The app closes while it installs.</p>
	{/if}
	{#if scanning && phase === 'idle'}<p class="muted" id={domId(p, 0)}>Finish or stop the scan first.</p>{/if}
	{#snippet actions()}
		<button type="button" class="not-now" onclick={onClose}>Not now</button>
		{#if phase === 'ready'}
			<button type="button" class="primary" onclick={() => onRestart?.()}>Restart</button>
		{:else}
			<button
				type="button"
				class="primary"
				disabled={scanning || phase === 'downloading'}
				aria-describedby={scanning ? domId(p, 0) : undefined}
				onclick={onUpdate}>Update</button
			>
		{/if}
	{/snippet}
</Dialog>
