<!--
  The one question before a rebuild, the same on a username's record and on a
  person: what is already known (KnownFacts), said together with what a
  rebuild does. State and actions live in BuildPage.
-->
<script lang="ts">
	import KnownFacts from '../KnownFacts.svelte';
	import NeedsLocalModel from './NeedsLocalModel.svelte';
	import Dialog from '../Dialog.svelte';
	import { suggestKnown } from '#lib/ai/anchors.ts';
	import type { AnchorInput, SiteExtraction } from '#lib/api/types.ts';
	import type { BuildPage } from '#lib/build.svelte.ts';

	let {
		build,
		extractions,
		usernames
	}: { build: BuildPage; extractions: readonly SiteExtraction[] | null; usernames: readonly string[] } = $props();

	let facts = $state<AnchorInput[]>([]);
	let typed = $state(false);
	let known: { commit: () => AnchorInput[] | null } | undefined = $state();
	const suggestions = $derived(suggestKnown(extractions ?? [], usernames, facts));
	const checked = $derived(build.canCheck && (facts.length > 0 || typed));

	// A copy each time it opens: Cancel changes nothing.
	$effect(() => {
		if (build.confirmOpen) facts = build.anchors.map((a) => ({ ...a }));
	});

	function rebuild() {
		const next = build.canCheck ? (known?.commit() ?? null) : [];
		if (!next) return;
		build.anchors = next;
		build.run({ rebuild: true });
	}
</script>

<Dialog
	open={build.confirmOpen}
	title="What do you already know?"
	onClose={() => (build.confirmOpen = false)}
	wide
	initialFocus={build.canCheck ? '.value' : '.keep'}
>
	<div class="ask">
		{#if build.canCheck}
			<p class="meta">Give at least one thing you are sure of. Every account is checked against it.</p>
			<KnownFacts bind:this={known} bind:typed {facts} onChange={(next) => (facts = next)} {suggestions} />
		{:else}
			<NeedsLocalModel />
		{/if}
		<p class="meta">This replaces the profile you have now. It uses the pages already saved; nothing is fetched from the sites.</p>
	</div>
	{#snippet actions()}
		<button type="button" class="keep" onclick={() => (build.confirmOpen = false)}>Cancel</button>
		<button type="button" class:primary={checked} onclick={rebuild}>{checked ? 'Check and rebuild' : 'Rebuild without checking'}</button>
	{/snippet}
</Dialog>

<style>
	.ask {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
