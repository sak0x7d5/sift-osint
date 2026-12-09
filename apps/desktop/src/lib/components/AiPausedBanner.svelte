<!--
	"AI paused" (Scan and the record page): a run's AI stopped because the
	hosted provider's daily allowance ran out. Persistent until the waiting
	pages are read. "Resume AI" reads them (build_profile with
	analyse_pending: no site is fetched again); it is off, with the time it
	comes back, while the allowance is known to be spent.
-->
<script lang="ts">
	import Callout from '#lib/components/ui/Callout.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { PauseBanner } from '#lib/ai/quota.ts';

	type Props = {
		banner: PauseBanner;
		/** A resume is running: its progress line, and Stop. */
		progress: string | null;
		onResume: () => void;
		onStop: () => void;
	};

	let { banner, progress, onResume, onStop }: Props = $props();
</script>

<Callout tone="caution" title={banner.text}>
	{#if progress}
		<span class="ink2">{progress}</span>
	{:else if banner.note}
		<span class="ink2">{banner.note}</span>
	{/if}
	{#snippet action()}
		{#if progress}
			<button type="button" onclick={onStop}><Icon name="square" />Stop</button>
		{:else}
			<button type="button" class="primary" disabled={banner.resumeDisabled} onclick={onResume}
				><Icon name="play" />Resume AI</button
			>
		{/if}
	{/snippet}
</Callout>

<style>
	.ink2 {
		color: var(--ink-2);
	}
</style>
