<!--
  One profile field: its label ("Full name"; the raw key in a tooltip), its
  values in the order the synthesis stored them, each with its SourceChip.
  CONFIDENT cards are solid; UNSURE cards are dashed and carry the Unsure
  mark (never the inconclusive glyph: confidence is not a scan status).

  Focusing or hovering the card tells the parent, which lights up the card's
  sources in the Sources rail; `highlighted` comes back the other way.
  Values are model output: text, never markup. An http(s) value gets an
  explicit Open button with the full address shown, never an auto-link.
-->
<script lang="ts">
	import ConfidenceMark from '../ui/ConfidenceMark.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import ExternalLink from '../ExternalLink.svelte';
	import SourceChip from './SourceChip.svelte';
	import type { ProfileRow } from '#lib/profile.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { fieldLabel } from '#lib/library.ts';

	type Props = {
		row: ProfileRow;
		tone: 'strong' | 'unsure';
		urls: ReadonlyMap<string, string | null>;
		allSources?: boolean;
		highlighted?: boolean;
		/** Colour the values by identity match (anchored profiles only). */
		matchTone?: boolean;
		onHighlight?: (on: boolean) => void;
	};

	let { row, tone, urls, allSources = false, highlighted = false, matchTone = false, onHighlight }: Props = $props();

	const label = $derived(fieldLabel(row.field));
</script>

<article
	class="fact"
	class:unsure={tone === 'unsure'}
	class:hl={highlighted}
	onpointerenter={() => onHighlight?.(true)}
	onpointerleave={() => onHighlight?.(false)}
	onfocusin={() => onHighlight?.(true)}
	onfocusout={(event) => {
		const next = event.relatedTarget;
		if (!(next instanceof Node) || !event.currentTarget.contains(next)) onHighlight?.(false);
	}}
>
	<header class="fname">
		{#if label !== row.field}
			<Tooltip text={row.field} focusable>
				{#snippet children()}<h3 class="label">{label}</h3>{/snippet}
			</Tooltip>
		{:else}
			<h3 class="label wrap-anywhere">{label}</h3>
		{/if}
		{#if tone === 'unsure'}<span class="mark"><ConfidenceMark level="unsure" /></span>{/if}
	</header>
	{#each row.entries as entry, i (i)}
		<div class="val">
			<div
				class="v wrap-anywhere"
				class:tone-strong={matchTone && tone === 'strong'}
				class:tone-unsure={matchTone && tone === 'unsure'}
				data-testid="profile-value"
			>
				{#if looksLikeUrl(entry.value)}
					<ExternalLink url={entry.value} />
				{:else}
					<span class="clamp">{entry.value}</span>
				{/if}
			</div>
			<SourceChip sources={entry.sources} {urls} expanded={allSources} />
		</div>
	{/each}
</article>

<style>
	.fact {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-3) var(--s-4);
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
		transition: border-color var(--m-fast) var(--ease);
	}
	.fact.unsure {
		border-style: dashed;
		border-color: color-mix(in srgb, var(--caution) 45%, var(--bg));
		background: transparent;
	}
	.fact.hl {
		border-color: var(--primary);
		box-shadow: inset 0 0 0 1px var(--primary);
	}
	.fname {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
	}
	.fname h3 {
		margin: 0;
		font: 500 var(--t-label) / 1.2 var(--font-mono);
		letter-spacing: 0.14em;
	}
	.mark {
		margin-left: auto;
	}
	.val {
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
		padding-top: var(--s-2);
		border-top: 1px solid var(--line);
		min-width: 0;
	}
	.val:first-of-type {
		border-top: 0;
		padding-top: 0;
	}
	.v {
		font-size: 0.9375rem;
		color: var(--ink-1);
	}
	.fact.unsure .v {
		color: var(--ink-2);
	}
	.v.tone-strong {
		color: var(--ink-1);
	}
	.v.tone-unsure {
		color: var(--ink-2);
	}
</style>
