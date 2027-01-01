<!--
	The Library's link to Connections: how many facts are shared, and by how
	many usernames. Drawn only when the feature is on and at least one value is
	shared (`showEntry`); a failed read draws nothing here, the Connections
	screen says why.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import Icon from '#lib/icons/Icon.svelte';
	import { plural } from '#lib/format.ts';
	import { holderCount, showEntry } from './connections.ts';
	import { SharedFactsLoad } from './shared.svelte.ts';

	const shared = new SharedFactsLoad();

	$effect(() => {
		void shared.load();
	});

	const facts = $derived(shared.facts);
</script>

{#if facts && showEntry(facts)}
	<a class="link" href={resolve('/connections')}
		><Icon name="link" />{plural(facts.length, 'fact')} shared by {plural(holderCount(facts), 'username')}</a
	>
{/if}

<style>
	.link {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		color: var(--primary);
		text-decoration: none;
	}
	.link:hover {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.link:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
</style>
