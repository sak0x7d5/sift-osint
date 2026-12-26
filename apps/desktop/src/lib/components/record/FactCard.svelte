<!--
  One profile field: its label ("Full name"; the raw key in a tooltip), its
  values in the order the synthesis stored them, each with its SourceChip.
  CONFIDENT cards are solid; UNSURE cards are dashed and carry the Unsure
  mark (never the inconclusive glyph: confidence is not a scan status).

  Focusing or hovering the card tells the parent, which lights up the card's
  sources in the Sources rail; `highlighted` comes back the other way.
  Values are model output: text, never markup. An http(s) value gets an
  explicit Open button with the full address shown, never an auto-link.

  A value with a `level` says why it has it (FactLevel) in place of its sites,
  and one click makes it strong, weak or wrong. Its card stands in a STRONG,
  WEAK or HIDDEN section, so it has the section's border and no mark.

  With a `corrector` every value has a remove button and its sources can be
  marked. `live`: values light up as they arrive.
-->
<script lang="ts">
	import ConfidenceMark from '../ui/ConfidenceMark.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import ExternalLink from '../ExternalLink.svelte';
	import FactLevel from './FactLevel.svelte';
	import SourceChip from './SourceChip.svelte';
	import type { LevelFact } from '#lib/api/types.ts';
	import type { ProfileRow } from '#lib/profile.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { fieldLabel } from '#lib/library.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import { domId } from '#lib/dom.ts';
	import type { AccountRef } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';

	type Props = {
		row: { field: string; entries: (ProfileRow['entries'][number] & { level?: LevelFact })[] };
		tone: 'strong' | 'unsure' | 'weak' | 'hidden';
		urls: ReadonlyMap<string, string | null>;
		allSources?: boolean;
		highlighted?: boolean;
		onHighlight?: (on: boolean) => void;
		corrector?: Corrector;
		/** Each source, as a correction names it. */
		accounts?: ReadonlyMap<string, AccountRef>;
		live?: boolean;
	};

	let {
		row,
		tone,
		urls,
		allSources = false,
		highlighted = false,
		onHighlight,
		corrector,
		accounts,
		live = false
	}: Props = $props();

	const label = $derived(fieldLabel(row.field));
</script>

{#snippet quick(does: string, value: string, icon: IconName, onclick: () => void)}
	<Tooltip text={does} side="left">
		{#snippet children(tip)}
			<button type="button" class="ghost sm" aria-label="{does}, {label}: {value}" aria-describedby={domId(tip, 0)} {onclick}
				><Icon name={icon} /></button
			>
		{/snippet}
	</Tooltip>
{/snippet}

<article
	class="fact"
	class:unsure={tone === 'unsure' || tone === 'weak'}
	class:hidden={tone === 'hidden'}
	class:hl={highlighted}
	class:live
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
	{#each row.entries as entry (entry.value)}
		{@const level = entry.level}
		<div class="val" class:levelled={level !== undefined}>
			{#if corrector}
				<span class="remove">
					{#if level}
						{@const next = level.level === 'weak' ? 'strong' : 'weak'}
						{@render quick(
							level.level === 'hidden' ? 'Bring it back' : `Make it ${next}`,
							entry.value,
							level.level === 'strong' ? 'arrow-down' : 'arrow-up',
							// What sift says itself needs no decision of the user's.
							() => void corrector.setLevel(level, level.said === 'wrong' || level.automatic === next ? null : next)
						)}
						{#if level.level !== 'hidden'}
							{@render quick('Wrong, leave it out', entry.value, 'x', () => void corrector.setLevel(level, 'wrong'))}
						{/if}
					{:else}
						{@render quick('Remove this fact', entry.value, 'x', () =>
							void corrector.remove(row.field, entry.value, entry.sources.map((name) => accounts?.get(name)?.username))
						)}
					{/if}
				</span>
			{/if}
			<div
				class="v wrap-anywhere"
				data-testid="profile-value"
			>
				{#if looksLikeUrl(entry.value)}
					<ExternalLink url={entry.value} />
				{:else}
					<span class="clamp">{entry.value}</span>
				{/if}
			</div>
			{#if level}
				<FactLevel fact={level} {urls} expanded={allSources} {corrector} {accounts} />
			{:else}
				<SourceChip sources={entry.sources} {urls} expanded={allSources} {corrector} {accounts} />
			{/if}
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
	.fact.hidden {
		border-style: dotted;
		border-color: var(--line-strong);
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
		position: relative;
		padding-top: var(--s-2);
		border-top: 1px solid var(--line);
		min-width: 0;
	}
	/* Quiet until it is wanted: one per fact, on a screen full of facts. */
	.remove {
		display: flex;
		position: absolute;
		z-index: 1;
		top: var(--s-1);
		right: calc(-1 * var(--s-2));
	}
	.val:first-of-type .remove {
		top: calc(-1 * var(--s-1));
	}
	.remove button {
		width: 1.625rem;
		padding: 0;
		color: var(--ink-3);
	}
	.val:hover .remove button,
	.remove button:focus-visible {
		color: var(--ink-1);
	}
	.remove + .v {
		padding-right: var(--s-5);
	}
	.levelled .remove + .v {
		padding-right: calc(2 * var(--s-5));
	}
	.live .val {
		animation: arrive 1.4s var(--ease);
	}
	@keyframes arrive {
		from {
			opacity: 0;
			background: color-mix(in srgb, var(--primary) 22%, transparent);
			box-shadow: 0 0 0 var(--s-1) color-mix(in srgb, var(--primary) 22%, transparent);
		}
		30% {
			opacity: 1;
		}
	}
	.val:first-of-type {
		border-top: 0;
		padding-top: 0;
	}
	.v {
		font-size: 0.9375rem;
		color: var(--ink-1);
	}
	.fact.hidden .v,
	.fact.unsure .v {
		color: var(--ink-2);
	}
</style>
