<!--
  What the cases add up to: usernames · accounts found · profiles built, and
  pages waiting for analysis only once the engine can say (null today, so the
  cell is not drawn). Each number once on the screen.

  CONNECTIONS SLOT: the Library passes `connections`, which renders
  connections/ConnectionsEntry.svelte (D8, values shared between usernames):
  one more cell, drawn only when something is shared.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import KpiStrip from '../ui/KpiStrip.svelte';
	import KpiCell from '../ui/KpiCell.svelte';
	import type { LibraryOverview } from '#lib/library.ts';

	let { overview, connections }: { overview: LibraryOverview; connections?: Snippet } = $props();
</script>

<KpiStrip label="Across all usernames">
	<KpiCell label="Usernames" icon="user" value={overview.usernames} />
	<KpiCell label="Accounts found" status="found" hit={overview.found > 0} value={overview.found} />
	<KpiCell label="Profiles" icon="file-text" value={overview.profiles} qualifier="built" />
	{#if overview.pending !== null}
		<KpiCell label="Pages waiting" icon="clock" value={overview.pending} qualifier="for analysis" />
	{/if}
	{#if connections}{@render connections()}{/if}
</KpiStrip>
