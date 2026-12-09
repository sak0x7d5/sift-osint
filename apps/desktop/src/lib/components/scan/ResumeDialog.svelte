<!--
	Resume (TAURI_UI_PLAN.md 3.2, TAURI_UI_DESIGN.md 7.10, scan.html): opens
	when the username already has stored results. Buttons only where they
	apply; focus starts on the main action and NEVER on Re-scan all. Re-scan
	all says in one line what it does (re-check every site, prune sites no
	longer in the list; re-read every hit with the model only when analysis
	is on, which is when the engine re-extracts).
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';

	type Props = {
		open: boolean;
		username: string;
		stored: number;
		total: number;
		analyse: boolean;
		/** Stored pages still waiting for analysis (null = unknown). */
		pending: number | null;
		/** Sites a resume would fetch, from the engine's `plan_scan`. It can be
		 * more than "total - stored": stored fast-mode rows that were not found
		 * are re-checked by a browser run. Absent: total - stored. */
		toCheck?: number | null;
		onClose: () => void;
		onView: () => void;
		onCheckNew: () => void;
		onAnalyse: () => void;
		onRescan: () => void;
	};

	let { open, username, stored, total, analyse, pending, toCheck = null, onClose, onView, onCheckNew, onAnalyse, onRescan }: Props =
		$props();

	const fresh = $derived(toCheck ?? Math.max(0, total - stored));
	/** Some of the sites to check are stored fast-mode rows, not new ones. */
	const rechecks = $derived(toCheck !== null && toCheck > Math.max(0, total - stored));
	const nothingNew = $derived(fresh === 0);
	const canAnalyse = $derived(analyse && pending !== null && pending > 0);
	const title = $derived(`${stored} results already stored of ${total} sites`);
</script>

<Dialog {open} {title} {onClose} initialFocus="[data-initial]">
	<p class="ink2">
		{#if nothingNew}
			<span class="wrap-anywhere">{username}</span> was scanned before and every site in the list has a stored result. Nothing
			is left to check.
		{:else}
			<span class="wrap-anywhere">{username}</span> was scanned before. Checking only the {fresh}
			{rechecks ? 'sites left to check' : 'new sites'} keeps everything you already have.{rechecks
				? ' That includes sites last checked in fast mode, which the browser checks again.'
				: ''}
		{/if}
	</p>
	<div class="note">
		<button type="button" class="sm" onclick={onRescan}><Icon name="refresh-cw" />Re-scan all {total}</button>
		<p class="meta">
			Re-scan all checks every site again{analyse ? ', re-reads every hit with the current model,' : ''} and removes stored results
			for sites no longer in the list.
		</p>
	</div>
	{#snippet actions()}
		<button type="button" class="ghost left" onclick={onClose}>Cancel</button>
		<button type="button" class:primary={nothingNew && !canAnalyse} data-initial={nothingNew && !canAnalyse ? '' : undefined} onclick={onView}
			>View results</button
		>
		{#if canAnalyse}
			<button type="button" class:primary={nothingNew} data-initial={nothingNew ? '' : undefined} onclick={onAnalyse}
				><Icon name="cpu" />Analyse {pending}</button
			>
		{/if}
		{#if !nothingNew}
			<button type="button" class="primary" data-initial="" onclick={onCheckNew}><Icon name="play" />Check {fresh} {rechecks ? 'sites' : 'new'}</button>
		{/if}
	{/snippet}
</Dialog>

<style>
	.ink2 {
		margin: 0;
		color: var(--ink-2);
	}
	.note {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--s-2);
		margin-top: var(--s-3);
		padding-top: var(--s-3);
		border-top: 1px solid var(--line);
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.left {
		margin-right: auto;
	}
</style>
