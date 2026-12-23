<!--
  A person's mark: the identicons of their first three usernames, overlapped,
  so the same patterns the Library shows say who is inside. Decorative (the
  name and the usernames are always written beside it). With no username
  linked it is the plain person icon in the same box.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '../ui/Identicon.svelte';

	let { usernames, size = 'sm' }: { usernames: readonly string[]; size?: 'sm' | 'lg' } = $props();
	const shown = $derived(usernames.slice(0, 3));
</script>

<span class="mark" class:lg={size === 'lg'} aria-hidden="true">
	{#if shown.length === 0}
		<span class="none"><Icon name="user" size={size === 'lg' ? 20 : 16} /></span>
	{:else}
		{#each shown as username (username)}<span class="one"><Identicon {username} {size} /></span>{/each}
	{/if}
</span>

<style>
	.mark {
		display: inline-flex;
		flex: none;
	}
	.one {
		display: inline-flex;
		border-radius: var(--r-1);
		box-shadow: 0 0 0 2px var(--raise-1);
	}
	.one + .one {
		margin-left: -0.4rem;
	}
	.lg .one {
		box-shadow: 0 0 0 3px var(--bg);
	}
	.lg .one + .one {
		margin-left: -1.25rem;
	}
	.none {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 1.5rem;
		height: 1.5rem;
		color: var(--ink-3);
		background: var(--bg);
		border: 1px dashed var(--line-strong);
		border-radius: var(--r-1);
	}
	.lg .none {
		width: 4rem;
		height: 4rem;
	}
</style>
