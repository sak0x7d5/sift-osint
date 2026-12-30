<!-- Holds the draft the way the settings page does, for ai-panel.test.ts. -->
<script lang="ts">
	import { urlProblem, type Draft } from '#lib/settings.ts';
	import AiPanel from '../AiPanel.svelte';

	let { saved, defaults, onState }: { saved: Draft; defaults: Draft; onState: (draft: Draft, missing: string | null) => void } = $props();
	// svelte-ignore state_referenced_locally
	let draft = $state.raw(saved);
	let missing = $state<string | null>(null);
	$effect(() => onState(draft, missing));
</script>

<AiPanel
	{draft}
	{saved}
	{defaults}
	readOnly={false}
	addressProblem={urlProblem(draft['ai.base_url'], { optional: false })}
	consentTick={0}
	bind:missing
	onSet={(values) => (draft = { ...draft, ...values })}
	onAgree={() => {}}
/>
