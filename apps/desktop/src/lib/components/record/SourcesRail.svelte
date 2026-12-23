<!--
  Every site the profile drew facts from, with how many shown values cite it,
  most first (see `sourceRail`); the count says "with facts" because that is
  what it counts, the same number as the build card's. Focusing or hovering a fact lights up
  its sources here; focusing or hovering a site here lights up its facts.
  Clicking a site keeps its facts lit (pressed) until it is clicked again,
  and with a `corrector` shows whose account it is said to be, to change.
  The one panel with corner ticks on the Profile tab.
-->
<script lang="ts">
	import StatusChip from '../ui/StatusChip.svelte';
	import Tag from '../ui/Tag.svelte';
	import AccountVerdict from './AccountVerdict.svelte';
	import VerdictMark from './VerdictMark.svelte';
	import type { AccountRef } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import type { RailSite } from '#lib/library.ts';
	import { plural } from '#lib/format.ts';

	type Props = {
		sites: readonly RailSite[];
		highlighted: ReadonlySet<string>;
		onHighlight: (name: string | null) => void;
		/** A clicked site keeps its facts lit until clicked again. */
		pinned: string | null;
		onPin: (name: string) => void;
		corrector?: Corrector;
		/** Each source, as a correction names it. */
		accounts?: ReadonlyMap<string, AccountRef>;
	};

	let { sites, highlighted, onHighlight, pinned, onPin, corrector, accounts }: Props = $props();
</script>

<aside class="rail" aria-label="Sources">
	<div class="panel tick">
		<header class="panel-h">
			<h2 class="label">Sources</h2>
			<span class="meta">{plural(sites.length, 'site')} with facts</span>
		</header>
		{#if sites.length === 0}
			<p class="meta pad">No shown fact names a source site.</p>
		{:else}
			<ul class="srcs">
				{#each sites as site, i (site.name)}
					{@const account = accounts?.get(site.name)}
					<li>
						<button
							type="button"
							class:hl={highlighted.has(site.name)}
							aria-pressed={pinned === site.name}
							onclick={() => onPin(site.name)}
							onpointerenter={() => onHighlight(site.name)}
							onpointerleave={() => onHighlight(null)}
							onfocus={() => onHighlight(site.name)}
							onblur={() => onHighlight(null)}
						>
							<StatusChip kind="found" iconOnly />
							<span class="name">
								<span class="wrap-anywhere">{site.name}</span>
								{#if site.noBrowser}<Tag variant="caution" text="fast check" />{/if}
								{#if corrector && account}<VerdictMark verdict={corrector.verdictOf(account)} />{/if}
							</span>
							<span class="n num">{i === 0 ? plural(site.facts, 'fact') : site.facts}</span>
						</button>
						{#if corrector && account && pinned === site.name}
							<div class="who">
								<AccountVerdict site={site.name} verdict={corrector.verdictOf(account)} onMark={(state) => void corrector.mark(account, state)} />
							</div>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</div>
	<p class="meta">
		Highlighted: the sources of the focused fact. Focus or hover a fact to see where it came from.{#if corrector}{' '}Wrong account? Click it
			here to say so.{/if}
	</p>
</aside>

<style>
	.rail {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		min-width: 0;
	}
	.panel {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.panel-h {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
		min-height: 2.25rem;
	}
	.panel-h h2 {
		margin: 0;
		font-size: var(--t-label);
	}
	.panel-h .meta {
		margin-left: auto;
	}
	.srcs {
		list-style: none;
		margin: 0;
		padding: var(--s-1);
		display: flex;
		flex-direction: column;
	}
	.who {
		padding: var(--s-1) var(--s-2) var(--s-3);
	}
	.srcs li > button {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		gap: var(--s-2);
		align-items: center;
		width: 100%;
		min-height: 0;
		background: none;
		border: 0;
		border-radius: var(--r-1);
		color: var(--ink-1);
		font: inherit;
		padding: 0.35rem var(--s-2);
		text-align: left;
		white-space: normal;
	}
	.srcs li > button:hover:not(:disabled),
	.srcs li > button.hl {
		background: var(--tint-accent);
	}
	.name {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-2);
		min-width: 0;
	}
	.n {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.pad {
		padding: var(--s-3);
	}
</style>
