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
		? 'A cloud provider cannot do it yet.'
		: 'Without one, sift only puts the facts together.'}
>
	{#snippet action()}<button type="button" class="sm" onclick={() => void goto(to('/settings?group=ai'))}>Set up a model</button>{/snippet}
</Callout>
