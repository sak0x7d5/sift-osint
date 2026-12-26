<!--
  Under a fact: why it is as strong as it is, in one line. The line opens the
  choice (Strong, Weak, Wrong) and every account that says it, each with the
  page's own words, so a wrong fact can be spotted without opening the site.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { LevelFact } from '#lib/api/types.ts';
	import { FACT_CHOICES, type AccountRef } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import { levelLabel, reasonText, saidLabel } from '#lib/levels.ts';
	import { fieldLabel } from '#lib/library.ts';
	import { sourceName } from '#lib/profile.ts';
	import Decision from './Decision.svelte';
	import SourceChip from './SourceChip.svelte';

	type Props = {
		fact: LevelFact;
		urls: ReadonlyMap<string, string | null>;
		/** "All sources": every account is listed without asking. */
		expanded?: boolean;
		corrector?: Corrector;
		accounts?: ReadonlyMap<string, AccountRef>;
	};

	let { fact, urls, expanded = false, corrector, accounts }: Props = $props();

	const words = $derived(new Map(fact.sources.map((source) => [sourceName(source), source.words])));
	// A level sift gave is one of the choices; Hidden is not.
	const chosen = $derived(fact.said ?? (fact.automatic === 'hidden' ? null : fact.automatic));
</script>

{#if fact.said !== null}
	<span class="yours"><Icon name="user" />You marked it {saidLabel(fact.said).toLowerCase()}</span>
{/if}
<SourceChip sources={[...words.keys()]} text={reasonText(fact)} {words} {urls} {expanded} {corrector} {accounts}>
	{#snippet top()}
		{#if corrector}
			<Decision
				caption="This fact is"
				label="How strong is {fieldLabel(fact.field)}: {fact.value}?"
				options={FACT_CHOICES}
				value={chosen}
				yours={fact.said !== null}
				by={fact.automatic === 'hidden' ? 'Hidden automatically' : 'Automatic'}
				back={levelLabel(fact.automatic)}
				onPick={(said) => void corrector.setLevel(fact, said)}
			/>
		{/if}
	{/snippet}
</SourceChip>

<style>
	.yours {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
		color: var(--primary);
		font-size: var(--t-meta);
	}
</style>
