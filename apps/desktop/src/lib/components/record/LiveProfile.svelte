<!--
  A profile while it is being built: what is happening now, a square for each
  page, and every fact read so far, each lighting up as its page is done. With
  anchors a fact waits under "Not checked yet" until its account is judged.
  The same piece on a record, on a person and on the Scan screen.

  Squares use the Scan screen's shapes (`.sq`): solid for a page with facts, a
  dot for none, a glow for the one being read. Site names and facts are data:
  text only.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { SiteExtraction } from '#lib/api/types.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import { readingOrder } from '#lib/library.ts';
	import { liveCounts, liveLayout, timeLeft, type LiveBuild, type LivePage, type LiveSection } from '#lib/live-profile.ts';
	import ConfidenceMark from '../ui/ConfidenceMark.svelte';
	import CorrectionsList from './CorrectionsList.svelte';
	import FactCard from './FactCard.svelte';
	import FactList from './FactList.svelte';
	import SourceChip from './SourceChip.svelte';

	type Props = {
		live: LiveBuild;
		title: string;
		/** What earlier runs read. */
		stored: readonly SiteExtraction[];
		username: string;
		/** Each account's address, by the name its source is shown under. */
		addresses: ReadonlyMap<string, string | null>;
		corrector?: Corrector;
		/** Absent once it has ended, or where something else stops it. */
		onStop?: () => void;
		/** Open the finished profile. */
		onOpen?: () => void;
	};

	let { live, title, stored, username, addresses, corrector, onStop, onOpen }: Props = $props();

	const prefix = uniquePrefix('live');
	const counts = $derived(liveCounts(live));
	const layout = $derived(liveLayout({ live, stored, username, corrections: corrector?.corrections }));
	const left = $derived(timeLeft(live));
	const reading = $derived(live.pages.find((page) => page.state === 'reading'));
	const squares = $derived(live.pages.filter((page) => page.state !== 'known'));

	const now = $derived.by(() => {
		if (live.stage === 'ready') return 'The profile is built.';
		if (live.stage === 'failed') return 'The profile could not be built. What was read is kept.';
		if (live.stage === 'stopped') return 'Stopped. What was read is kept.';
		if (live.stage === 'none') return 'No profile was built.';
		if (live.stage === 'judging') {
			if (!live.anchored) return 'Merging the facts…';
			const judged = live.pages.filter((page) => page.verdict !== null).length;
			return `Checking accounts against what you know${judged > 0 ? `: ${judged} done` : '…'}`;
		}
		if (reading) return null;
		if (live.model_starting) return 'Starting the model…';
		return counts.toRead > 0 || onStop ? 'Getting ready…' : 'Facts appear here as soon as the first account is read.';
	});

	const progress = $derived(
		[live.closed ? `${counts.read} of ${plural(counts.total, 'page')} read` : `${plural(counts.read, 'page')} read, more may come`, left]
			.filter((part) => part !== null)
			.join(' · ')
	);
	const over = $derived(live.stage !== 'reading' && live.stage !== 'judging');
	// Pages left unread stay stored, for the next build.
	const waiting = $derived(over ? counts.left + counts.toRead : counts.left);
	const tally = $derived(
		[
			`${counts.withFacts} with facts`,
			`${counts.noFacts} without`,
			...(waiting > 0 ? [over ? `${waiting} not read, kept for the next build` : `${waiting} could not be read yet`] : [])
		].join(' · ')
	);

	function shape(page: LivePage): string {
		if (page.state === 'reading') return 'running';
		if (page.state === 'left') return 'inconclusive';
		if (page.state === 'read') return page.fact_count > 0 ? 'found' : 'absent';
		return 'unchecked';
	}
	const say: Record<LiveSection['id'], string> = $derived({
		confident: 'from accounts that match what you know',
		unsure: 'from accounts that may belong to someone else',
		open: live.stage === 'ready' ? 'in the profile' : 'found so far'
	});
</script>

<section class="live" aria-labelledby={domId(prefix, 0)} data-testid="live-profile">
	<div class="card">
		<div class="top">
			<h2 id={domId(prefix, 0)}>{title}</h2>
			{#if onOpen && live.stage === 'ready'}
				<button type="button" class="primary" onclick={onOpen}><Icon name="user" />Open the profile</button>
			{:else if onStop}
				<button type="button" onclick={onStop}><Icon name="square" />Stop<kbd>Esc</kbd></button>
			{/if}
		</div>
		<p class="now">
			{#if now !== null}{now}{:else if reading}<span class="sq" data-k="running"></span><span class="wrap-anywhere"
					>Reading <b>{reading.site_name}</b>{#if reading.username !== undefined}{' '}<span class="owner">{reading.username}</span>{/if}</span
				>{/if}
		</p>
		{#if squares.length > 0}
			<div class="pages" aria-hidden="true">
				{#each squares as page (page.site_id)}<span class="sq" data-k={shape(page)}></span>{/each}
			</div>
			<p class="meta num"><span>{progress}</span><span>{tally}</span></p>
		{/if}
	</div>

	{#if corrector}<CorrectionsList {corrector} />{/if}
	{#each layout.sections as section (section.id)}
		<section class="block" aria-label={section.id === 'open' ? 'Found so far' : section.id === 'confident' ? 'Confident' : 'Unsure'}>
			<div class="head">
				{#if section.id !== 'open'}<ConfidenceMark level={section.id} />{:else if live.anchored}<h3 class="label">Not checked yet</h3>{/if}
				<span class="meta">{plural(section.values, 'fact')} {say[section.id]}</span>
			</div>
			<FactList unsure={section.id === 'unsure'}>
				{#each readingOrder(section.rows) as row (row.field)}
					<FactCard
						{row}
						tone={section.id === 'unsure' ? 'unsure' : 'strong'}
						urls={addresses}
						accounts={layout.accounts}
						{corrector}
						live
					/>
				{/each}
			</FactList>
		</section>
	{/each}
	{#if layout.excluded.length > 0}
		<div class="out">
			<h3 class="label">Left out, not them</h3>
			<SourceChip sources={layout.excluded} urls={addresses} accounts={layout.accounts} {corrector} />
		</div>
	{/if}
</section>

<style>
	.live {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-width: 0;
	}
	.card {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		padding: var(--s-4);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
	}
	h2 {
		margin: 0;
		font: 600 var(--t-title) / 1.25 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-1);
	}
	p {
		margin: 0;
	}
	.now {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		color: var(--ink-1);
	}
	.owner {
		font: 400 var(--t-meta) / 1.3 var(--font-mono);
		color: var(--ink-2);
	}
	.pages {
		display: flex;
		flex-wrap: wrap;
		gap: 4px;
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.num {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--s-1) var(--s-4);
	}
	b {
		font-weight: 600;
	}
	.block {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--s-2);
	}
	.head h3,
	.out h3 {
		margin: 0;
	}
	.out {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
</style>
