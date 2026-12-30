<!--
  One profile field, a row of a FactList: its label ("Full name"; the raw key
  in a tooltip), then its values in the order the synthesis stored them, each
  with its sources on the same line. The section above says how sure it is.

  Focusing or hovering the row tells the parent, which lights up the row's
  sources in the Sources rail; `highlighted` comes back the other way.
  Values are model output: text, never markup. An http(s) value gets an
  explicit Open button with the full address shown, never an auto-link.

  With a `corrector` every value has a remove button and its sources can be
  marked. `live`: values light up as they arrive.
-->
<script lang="ts">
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
				{#snippet children()}<h3>{label}</h3>{/snippet}
			</Tooltip>
		{:else}
			<h3 class="wrap-anywhere">{label}</h3>
		{/if}
	</header>
	<div class="values">
		{#each row.entries as entry (entry.value)}
			<div class="val" class:fixed={!corrector}>
				<div class="v wrap-anywhere" data-testid="profile-value">
					{#if looksLikeUrl(entry.value)}
						<ExternalLink url={entry.value} />
					{:else}
						<span class="clamp">{entry.value}</span>
					{/if}
				</div>
				<SourceChip sources={entry.sources} {urls} expanded={allSources} {corrector} {accounts} />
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
			</div>
		{/each}
	</div>
</article>

<style>
	.fact {
		display: grid;
		grid-template-columns: 8rem minmax(0, 1fr);
		gap: var(--s-3);
		padding: var(--s-1) var(--s-4);
		min-width: 0;
		transition: background var(--m-fast) var(--ease);
	}
	.fact.hl {
		background: var(--tint-accent);
		box-shadow: inset 2px 0 0 var(--primary);
	}
	.fname,
	.val {
		min-height: 2rem;
	}
	.fname {
		display: flex;
		align-items: center;
		align-self: start;
		min-width: 0;
	}
	.fname h3 {
		margin: 0;
		font: 400 var(--t-meta) / 1.3 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-2);
	}
	.values {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	/* Value, its sources, remove; an open source list takes the row below. */
	.val {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 14rem) 1.625rem;
		gap: 0 var(--s-3);
		align-items: center;
		min-width: 0;
	}
	.val.fixed {
		grid-template-columns: minmax(0, 1fr) minmax(0, 14rem);
	}
	.v {
		padding: var(--s-1) 0;
		font-size: 0.9375rem;
		color: var(--ink-1);
	}
	.val > :global(ul.list) {
		grid-column: 1 / -1;
		order: 1;
		margin-bottom: var(--s-2);
	}
	.val > .remove {
		grid-column: 3;
	}
	/* Quiet until it is wanted: one per fact, on a screen full of facts. */
	.remove button {
		width: 1.625rem;
		padding: 0;
		color: var(--ink-3);
	}
	.val:hover .remove button,
	.remove button:focus-visible {
		color: var(--ink-1);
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
	@container (max-width: 34rem) {
		.fact {
			grid-template-columns: minmax(0, 1fr);
			gap: 0;
			padding-top: var(--s-2);
		}
		.fname {
			min-height: 0;
		}
		.val,
		.val.fixed {
			grid-template-columns: minmax(0, 1fr) 1.625rem;
		}
		.val > :global(.src) {
			grid-row: 2;
		}
		.val > .remove {
			grid-column: 2;
		}
	}
</style>
