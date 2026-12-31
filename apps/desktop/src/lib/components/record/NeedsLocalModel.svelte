<!--
  Checking accounts against known facts runs only on a model on this PC (the
  engine refuses it on a hosted one, after reading every page). Said before
  the build instead of after it.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import Callout from '../ui/Callout.svelte';

	const hosted = $derived(app.status?.ai.is_cloud ?? false);
</script>

<Callout
	title="Checking accounts needs a model on this PC"
	text={hosted
		? 'The cloud provider you use now can read the pages, but not check whose they are.'
		: 'Without one, sift can only put the facts together, not check whose they are.'}
>
	{#snippet action()}<button type="button" class="sm" onclick={() => void goto(to('/settings?group=ai'))}>Set up a model</button>{/snippet}
</Callout>
