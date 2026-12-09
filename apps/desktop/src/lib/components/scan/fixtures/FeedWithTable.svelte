<!-- Test fixture: the found feed switched to its full Findings table. -->
<script lang="ts">
	import FoundFeed from '../FoundFeed.svelte';
	import FindingsTable from '../../FindingsTable.svelte';
	import type { FeedRow } from '../scan';

	let { rows }: { rows: FeedRow[] } = $props();
</script>

<FoundFeed title="Found" {rows} total={rows.length} showAll={true} onShowAll={() => {}} onOpen={() => {}}>
	{#snippet table()}
		<FindingsTable {rows} />
	{/snippet}
</FoundFeed>
