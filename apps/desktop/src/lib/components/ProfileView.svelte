<!--
  A stored profile as a dossier. The layout rules are the CLI's
  `render_profile`, in `#lib/profile.ts`, unchanged: the no-anchors caveat,
  ANCHORS, CONFIDENT and UNSURE as separate headed sections (never merged,
  never told apart by colour alone: UNSURE cards are dashed and marked),
  MATCHING for anchored profiles, then the notes. Order, caps and hiding are
  profile.ts's; this file only draws. Presentation only: no API calls.

  Every value is model output or user input: text, never markup, never
  auto-linked. A value that is an http(s) address gets an explicit Open
  button with the full address visible, in the Tab order.

  Keys (handled by the record page): S toggles All sources, V the notes.
-->
<script lang="ts">
	import type { ProfileSynthesis } from '#lib/api/types.ts';
	import { profileLayout } from '#lib/profile.ts';
	import { fieldLabel, sourceAccounts, sourceRail, sourceUrls, type KnownRecord } from '#lib/library.ts';
	import { plural } from '#lib/format.ts';
	import Callout from './ui/Callout.svelte';
	import ConfidenceMark from './ui/ConfidenceMark.svelte';
	import EmptyState from './ui/EmptyState.svelte';
	import ToggleButton from './ui/ToggleButton.svelte';
	import FactCard from './record/FactCard.svelte';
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
			{#if layout.caveat}
				<Callout
					tone="caution"
					title="No anchors used"
					text="These facts may describe different people who {profile.person === undefined
						? 'share this username'
						: 'use the same usernames'}. Add an anchor you already know (an email, a real name) to separate them."
				/>
			{/if}

			{#if layout.matchKey}
				<p class="key">Matched to the anchors: CONFIDENT holds the strong identity matches, UNSURE the unsure ones.</p>
			{/if}

			{#if layout.anchors.length > 0}
				<section class="block" aria-labelledby="dossier-anchors">
					<div class="section-h"><h2 class="label" id="dossier-anchors">ANCHORS</h2></div>
					<dl class="anchors">
						{#each layout.anchors as anchor, i (i)}
							<div class="anchor">
								<dt class="wrap-anywhere">{fieldLabel(anchor.field)}</dt>
								<dd>
									<span class="wrap-anywhere" data-testid="anchor-value">{anchor.value}</span>
									{#if anchor.qualifier}
										{#each anchor.qualifier.split(' · ') as part, j (j)}<span class="tag">{part}</span>{/each}
									{/if}
								</dd>
							</div>
						{/each}
					</dl>
				</section>
			{/if}

			{#each layout.sections as section, s (section.heading)}
				<section class="block" aria-label={section.heading === 'CONFIDENT' ? 'Confident' : 'Unsure'}>
					<div class="section-h">
						<ConfidenceMark level={section.tone === 'strong' ? 'confident' : 'unsure'} />
						<h2 class="visually-hidden">{section.heading}</h2>
						<span class="count">
							{section.tone === 'strong'
								? plural(section.rows.length, 'field')
								: `${plural(section.rows.length, 'field')} · shown as found, not confirmed`}
						</span>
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
					<div class="facts">
						{#each section.rows as row (row.field)}
							{@const key = `${section.tone}\u0000${row.field}`}
							<FactCard
								{row}
								tone={section.tone}
								{urls}
								{allSources}
								matchTone={layout.anchored}
								highlighted={factLit(key)}
								{corrector}
								{accounts}
								onHighlight={(on) => {
									if (on) hoveredFact = key;
									else if (hoveredFact === key) hoveredFact = null;
								}}
							/>
						{/each}
					</div>
				</section>
			{/each}

			{#if layout.matching.length > 0}
				<section class="block" aria-labelledby="dossier-matching">
					<div class="section-h"><h2 class="label" id="dossier-matching">MATCHING</h2></div>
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
	.section-h h2.label {
		margin: 0;
		font-size: var(--t-label);
	}
	.key {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.count {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.spacer {
		flex: 1;
	}
	.facts {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
		gap: var(--s-3);
		align-items: start;
	}
	.anchors,
	.matching {
		margin: 0;
		display: grid;
		gap: var(--s-2);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-3) var(--s-4);
	}
	.anchor,
	.group {
		display: grid;
		grid-template-columns: 10rem minmax(0, 1fr);
		gap: var(--s-3);
		align-items: baseline;
	}
	.anchor dt,
	.group dt {
		font: 500 var(--t-label) / 1.3 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.anchor dd,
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
		.anchor,
		.group {
			grid-template-columns: minmax(0, 1fr);
			gap: 0;
		}
	}
</style>
