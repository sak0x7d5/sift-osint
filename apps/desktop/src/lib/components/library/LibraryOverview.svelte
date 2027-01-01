<!--
  What the cases add up to, in one line: context, not the point of the screen.
  Pages waiting for analysis only once the engine can say. `connections` adds
  the link to the facts usernames share, when there are any.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { plural } from '#lib/format.ts';
	import type { LibraryOverview } from '#lib/library.ts';

	let { overview, connections }: { overview: LibraryOverview; connections?: Snippet } = $props();
</script>

<p class="overview" data-testid="library-overview">
	<span>{plural(overview.usernames, 'username')}</span>
	<span>{plural(overview.found, 'account')} found</span>
	<span>{plural(overview.profiles, 'profile')} built</span>
	{#if overview.pending !== null && overview.pending > 0}<span>{plural(overview.pending, 'page')} not read yet</span>{/if}
	{#if connections}{@render connections()}{/if}
</p>

<style>
	.overview {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-5);
		margin: 0;
		color: var(--ink-2);
	}
</style>
