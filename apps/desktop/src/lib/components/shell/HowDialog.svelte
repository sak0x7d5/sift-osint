<!-- "How sift works", opened again from the rail or the palette. -->
<script lang="ts">
	import Dialog from '../Dialog.svelte';
	import HowItWorks from '../HowItWorks.svelte';
	import { overlays } from './overlays.svelte.ts';
</script>

<Dialog open={overlays.open === 'how'} title="How sift works" onClose={() => overlays.close()} wide>
	<HowItWorks />
	{#snippet actions()}<button type="button" class="primary" onclick={() => overlays.close()}>Close</button>{/snippet}
</Dialog>
