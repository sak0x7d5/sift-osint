<!--
  Whose account is this? Theirs, Unsure or Not them. `keys` shows the
  single-letter keys (the screen handles them).
-->
<script lang="ts">
	import type { AccountState } from '#lib/api/types.ts';
	import { ACCOUNT_STATES, AUTOMATIC_KEY, stateLabel, type Verdict } from '#lib/corrections.ts';
	import Decision from './Decision.svelte';

	type Props = {
		site: string;
		verdict: Verdict;
		/** What an automatic decision rests on. */
		automatic?: string;
		keys?: boolean;
		/** Asks on a line of its own. */
		caption?: string;
		onMark: (state: AccountState | null) => void;
	};

	let { site, verdict, automatic = 'Automatic', keys = false, caption, onMark }: Props = $props();
</script>

<Decision
	label="Whose account is {site}?"
	{caption}
	options={ACCOUNT_STATES}
	value={verdict.state}
	yours={verdict.yours}
	by={verdict.state === null ? 'Not judged yet' : automatic}
	back={verdict.automatic && stateLabel(verdict.automatic)}
	backKey={keys ? AUTOMATIC_KEY : undefined}
	onPick={onMark}
/>
