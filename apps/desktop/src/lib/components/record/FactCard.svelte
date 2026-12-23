<!--
  One profile field: its label ("Full name"; the raw key in a tooltip), its
  values in the order the synthesis stored them, each with its SourceChip.
  CONFIDENT cards are solid; UNSURE cards are dashed and carry the Unsure
  mark (never the inconclusive glyph: confidence is not a scan status).

  Focusing or hovering the card tells the parent, which lights up the card's
  sources in the Sources rail; `highlighted` comes back the other way.
  Values are model output: text, never markup. An http(s) value gets an
  explicit Open button with the full address shown, never an auto-link.

  With a `corrector` every value has a remove button and its sources can be
  marked. `live`: values light up as they arrive.
-->
<script lang="ts">
	import ConfidenceMark from '../ui/ConfidenceMark.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import ExternalLink from '../ExternalLink.svelte';
	import SourceChip from './SourceChip.svelte';
	import type { ProfileRow } from '#lib/profile.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { fieldLabel } from '#lib/library.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { domId } from '#lib/dom.ts';
	import type { AccountRef } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';

	type Props = {
		row: ProfileRow;
		tone: 'strong' | 'unsure';
		urls: ReadonlyMap<string, string | null>;
		allSources?: boolean;
		highlighted?: boolean;
		/** Colour the values by identity match (anchored profiles only). */
		matchTone?: boolean;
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
		matchTone = false,
		onHighlight,
		corrector,
		accounts,
		live = false
	}: Props = $props();

	const label = $derived(fieldLabel(row.field));
</script>

<article
	class="fact"
	class:unsure={tone === 'unsure'}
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
		<div class="val">
			{#if corrector}
				<span class="remove">
					<Tooltip text="Remove this fact" side="left">
						{#snippet children(tip)}
							<button
								type="button"
								class="ghost sm"
								aria-label="Remove {label}: {entry.value}"
								aria-describedby={domId(tip, 0)}
								onclick={() =>
									void corrector.remove(row.field, entry.value, entry.sources.map((name) => accounts?.get(name)?.username))}
								><Icon name="x" /></button
							>
						{/snippet}
					</Tooltip>
				</span>
			{/if}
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
			<SourceChip sources={entry.sources} {urls} expanded={allSources} {corrector} {accounts} />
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
		position: relative;
		padding-top: var(--s-2);
		border-top: 1px solid var(--line);
		min-width: 0;
	}
	/* Quiet until it is wanted: one per fact, on a screen full of facts. */
	.remove {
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
