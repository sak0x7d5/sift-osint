<!--
  A stored profile as a dossier: CONFIDENT (NOT CHECKED when there was no known
  fact to check against) and UNSURE as separate headed lists, never merged and
  never told apart by colour alone, MATCHING for checked profiles, then the
  notes. What is in it is `#lib/profile.ts`'s, as the CLI prints it; only the
  order of the fields is this screen's (`readingOrder`). The bar above it says
  what it was checked against. Presentation only: no API calls.

  Every value is model output or user input: text, never markup, never
  auto-linked. A value that is an http(s) address gets an explicit Open
  button with the full address visible, in the Tab order.

  Keys (handled by the record page): S toggles All sources, V the notes.
-->
<script lang="ts">
	import type { ProfileSynthesis } from '#lib/api/types.ts';
	import { profileLayout } from '#lib/profile.ts';
	import { factLevel, readingOrder, sourceAccounts, sourceRail, sourceUrls, type FactLevel, type KnownRecord } from '#lib/library.ts';
	import { plural } from '#lib/format.ts';
	import ConfidenceMark from './ui/ConfidenceMark.svelte';
	import EmptyState from './ui/EmptyState.svelte';
	import ToggleButton from './ui/ToggleButton.svelte';
	import FactCard from './record/FactCard.svelte';
	import FactList from './record/FactList.svelte';
	import SourcesRail from './record/SourcesRail.svelte';
	import { correctionCount } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';

	let {
		profile,
		record,
		corrector,
		allSources = $bindable(false),
		notesOpen = $bindable(false)
	}: {
		profile: ProfileSynthesis;
		/** For the rail's `fast check` tags; optional. */
		record?: KnownRecord;
		/** Lets facts be removed and accounts be marked. */
		corrector?: Corrector;
		allSources?: boolean;
		notesOpen?: boolean;
	} = $props();

	/** What each level means, next to it, so nobody has to guess. */
	const SAY: Record<FactLevel, { name: string; means: string }> = {
		confident: { name: 'Confident', means: 'from accounts that match what you know' },
		unsure: { name: 'Unsure', means: 'from accounts that may belong to someone else' },
		unchecked: { name: 'Not checked', means: 'found on the pages' }
	};
	const layout = $derived(profileLayout(profile));
	const urls = $derived(sourceUrls(profile));
	const accounts = $derived(sourceAccounts(profile));
	const corrected = $derived(corrector !== undefined && correctionCount(corrector.corrections) > 0);
	const rail = $derived(sourceRail(profile, layout, record));
	const noteCount = $derived(layout.notes.length);

	// Bidirectional highlight: a focused/hovered fact lights its sources in
	// the rail; a focused/hovered (or pinned) rail site lights its facts.
	let hoveredFact: string | null = $state(null);
	let hoveredSite: string | null = $state(null);
	let pinnedSite: string | null = $state(null);
	const activeSite = $derived(hoveredSite ?? pinnedSite);

	const factSources = $derived.by(() => {
		const map = new Map<string, Set<string>>();
		for (const section of layout.sections) {
			for (const row of section.rows) {
				map.set(`${section.tone}\u0000${row.field}`, new Set(row.entries.flatMap((e) => e.sources)));
			}
		}
		return map;
	});
	const litSites = $derived.by(() => {
		const lit = new Set<string>();
		if (hoveredFact) for (const name of factSources.get(hoveredFact) ?? []) lit.add(name);
		if (activeSite) lit.add(activeSite);
		return lit;
	});

	function factLit(key: string): boolean {
		if (hoveredFact === key) return true;
		return activeSite !== null && (factSources.get(key)?.has(activeSite) ?? false);
	}
</script>

{#snippet notes()}
	{#if noteCount > 0}
		<div class="notes">
			<ToggleButton
				pressed={notesOpen}
				onToggle={() => (notesOpen = !notesOpen)}
				label="{plural(noteCount, 'note')} about how this was built"
				icon="info"
				shortcut="V"
				size="sm"
			/>
			{#if notesOpen}
				<ul class="note-list">
					{#each layout.notes as note, i (i)}
						<li class="wrap-anywhere">{note}</li>
					{/each}
				</ul>
			{/if}
		</div>
	{/if}
{/snippet}

<div class="dossier" class:no-rail={layout.sections.length === 0}>
	<div class="main">
		{#if layout.empty}
			<div class="card">
				<EmptyState icon="file-text" text="No profile facts were available" note={corrected
						? 'Your corrections leave no fact in it.'
						: 'The profile was built, but none of the pages gave a fact it could keep.'} />
			</div>
			{@render notes()}
		{:else}
			{#each layout.sections as section, s (section.heading)}
				{@const level = factLevel(layout, section.tone)}
				<section class="block" aria-label={SAY[level].name}>
					<div class="section-h">
						<h2><ConfidenceMark {level} /></h2>
						<span class="count">{SAY[level].means}</span>
						{#if s === 0}
							<span class="spacer"></span>
							<ToggleButton
								pressed={allSources}
								onToggle={() => (allSources = !allSources)}
								label="All sources"
								icon="link"
								shortcut="S"
								size="sm"
							/>
						{/if}
					</div>
					<FactList unsure={section.tone === 'unsure'}>
						{#each readingOrder(section.rows) as row (row.field)}
							{@const key = `${section.tone}\u0000${row.field}`}
							<FactCard
								{row}
								tone={section.tone}
								{urls}
								{allSources}
								highlighted={factLit(key)}
								{corrector}
								{accounts}
								onHighlight={(on) => {
									if (on) hoveredFact = key;
									else if (hoveredFact === key) hoveredFact = null;
								}}
							/>
						{/each}
					</FactList>
				</section>
			{/each}

			{#if layout.matching.length > 0}
				<section class="block" aria-labelledby="dossier-matching">
					<div class="section-h"><h2 class="label" id="dossier-matching">Matching</h2></div>
					<dl class="matching">
						{#each layout.matching as group (group.label)}
							<div class="group">
								<dt>{group.label} <span class="count">{group.sites.length}</span></dt>
								<dd>
									<ul>
										{#each group.sites as site, i (i)}<li class="wrap-anywhere">{site}</li>{/each}
									</ul>
								</dd>
							</div>
						{/each}
					</dl>
				</section>
			{/if}

			{@render notes()}
		{/if}
	</div>
	{#if layout.sections.length > 0}
		<SourcesRail
			sites={rail}
			highlighted={litSites}
			onHighlight={(name) => (hoveredSite = name)}
			pinned={pinnedSite}
			onPin={(name) => (pinnedSite = pinnedSite === name ? null : name)}
			{corrector}
			{accounts}
		/>
	{/if}
</div>

<style>
	.dossier {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 17rem;
		gap: var(--s-5);
		align-items: start;
	}
	.dossier.no-rail {
		grid-template-columns: minmax(0, 1fr);
	}
	.dossier > :global(.rail) {
		position: sticky;
		top: 0;
	}
	.main {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-width: 0;
	}
	.card {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-5) var(--s-4);
	}
	.block {
		display: flex;
		flex-direction: column;
	}
	.section-h {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		margin-bottom: var(--s-3);
		flex-wrap: wrap;
	}
	.section-h h2 {
		margin: 0;
		line-height: 1;
	}
	.section-h h2.label {
		font-size: var(--t-label);
	}
	.count {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.spacer {
		flex: 1;
	}
	.matching {
		margin: 0;
		display: grid;
		gap: var(--s-2);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-3) var(--s-4);
	}
	.group {
		display: grid;
		grid-template-columns: 10rem minmax(0, 1fr);
		gap: var(--s-3);
		align-items: baseline;
	}
	.group dt {
		font: 500 var(--t-label) / 1.3 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.group dd {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-2);
		align-items: center;
		color: var(--ink-1);
		min-width: 0;
	}
	.group ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-3);
	}
	.notes {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--s-2);
	}
	.note-list {
		margin: 0;
		padding: var(--s-3) var(--s-4) var(--s-3) var(--s-6);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		color: var(--ink-1);
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		align-self: stretch;
	}
	@media (max-width: 1200px) {
		.dossier {
			grid-template-columns: minmax(0, 1fr);
		}
		.dossier > :global(.rail) {
			position: static;
		}
	}
	@media (max-width: 760px) {
			.group {
			grid-template-columns: minmax(0, 1fr);
			gap: 0;
		}
	}
</style>
