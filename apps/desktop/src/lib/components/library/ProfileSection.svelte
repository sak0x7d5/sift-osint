<!--
  Record > Profile: the build card, then the stored profile as a dossier.
  Viewing never writes. Build, Rebuild and Anchors run through `build`
  (the record screen owns the job, the confirm and the anchors); without it
  (a plain browser) they are real controls, disabled with the reason.

  Card states (plan 3.3, kept): no evidence -> scan with analysis; evidence
  but no profile -> Build; profile -> built date, anchors, Rebuild. Plus the
  unreadable profile (danger callout + Rebuild) and no model set up.

  While a build runs its live view stands in for all of that. With a
  `corrector` the profile can be corrected, during a build too.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import ProfileView from '../ProfileView.svelte';
	import Callout from '../ui/Callout.svelte';
	import EmptyState from '../ui/EmptyState.svelte';
	import RelativeTime from '../ui/RelativeTime.svelte';
	import CorrectionsList from '../record/CorrectionsList.svelte';
	import DisabledAction from '../record/DisabledAction.svelte';
	import LiveProfile from '../record/LiveProfile.svelte';
	import { REASONS } from '../record/actions.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { LevelFact, SiteExtraction } from '#lib/api/types.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import type { LiveBuild } from '#lib/live-profile.ts';
	import { plural } from '#lib/format.ts';
	import { sourceName } from '#lib/profile.ts';
	import { extractionSummary, sourceRail, type KnownRecord } from '#lib/library.ts';

	export type BuildControls = {
		/** A build is running for this record. */
		running: boolean;
		/** Anchors set for the next build. */
		anchorCount: number;
		/** First build (false) or Rebuild (true; the screen confirms first). */
		onBuild: (rebuild: boolean) => void;
		onAnchors: () => void;
		onStop: () => void;
		/** The profile being built; null when none is. */
		live: LiveBuild | null;
	};

	let {
		record,
		facts,
		person = false,
		outdated = false,
		countsKnown,
		aiConfigured,
		extractions,
		allSources = $bindable(false),
		notesOpen = $bindable(false),
		onShowAccounts,
		build,
		corrector
	}: {
		record: KnownRecord;
		/** The profile's facts with their levels. */
		facts: readonly LevelFact[];
		/** The record is a person's: several usernames put together. */
		person?: boolean;
		/** The usernames, or their facts, changed since the profile was built. */
		outdated?: boolean;
		countsKnown: boolean;
		/** A model is set up (`app.status.ai.configured`). */
		aiConfigured: boolean;
		/** null while they load (or when they could not be read). */
		extractions: readonly SiteExtraction[] | null;
		allSources?: boolean;
		notesOpen?: boolean;
		onShowAccounts?: () => void;
		/** The live build, when the engine can run one. */
		build?: BuildControls;
		corrector?: Corrector;
	} = $props();

	type CardState = 'unreadable' | 'profile' | 'no-model' | 'no-evidence' | 'evidence';
	const summary = $derived(extractions ? extractionSummary(extractions) : null);
	const card: CardState = $derived.by(() => {
		if (record.profile_unreadable) return 'unreadable';
		if (record.profile) return 'profile';
		// An unanchored build merges stored facts and needs no model.
		if (!aiConfigured && !(build && countsKnown && record.usable_evidence > 0)) return 'no-model';
		// "No evidence" is claimed only when it is known: from the engine's
		// counts, or from extractions that were all read and gave nothing.
		if (countsKnown) return record.usable_evidence === 0 && record.pending_analysis === 0 ? 'no-evidence' : 'evidence';
		if (summary && summary.withFacts === 0 && summary.never === 0) return 'no-evidence';
		return 'evidence';
	});

	const sitesWithFacts = $derived(record.profile ? sourceRail(record.profile, facts).length : 0);
	const anchorCount = $derived(record.profile?.anchors.length ?? 0);
	const addresses = $derived(new Map(record.accounts.map((account) => [sourceName(account), account.url])));

	function scanAgain() {
		void goto(to(`/scan?username=${encodeURIComponent(record.username)}`));
	}
</script>

<div class="profile-section">
	{#if build?.live}
		<LiveProfile
			live={build.live}
			title="Building the profile"
			stored={extractions ?? []}
			username={record.username}
			{addresses}
			{corrector}
			onStop={build.running ? build.onStop : undefined}
		/>
	{:else if card === 'unreadable'}
		<Callout
			tone="danger"
			title="The stored profile could not be read"
			text="It may come from a newer or damaged version. Rebuilding replaces it from the facts already saved; nothing is fetched again."
		>
			{#snippet action()}
				{#if build}
					<button type="button" disabled={build.running} onclick={() => build.onBuild(true)}><Icon name="refresh-cw" />Rebuild profile</button>
				{:else}
					<DisabledAction label="Rebuild profile" icon="refresh-cw" reason={REASONS.build} />
				{/if}
			{/snippet}
		</Callout>
	{:else if card === 'profile'}
		{#if outdated}
			<Callout
				tone="caution"
				title="This profile is out of date"
				text="The usernames, or what is known about them, changed after it was built. Rebuild it to bring it up to date; nothing is fetched again."
			/>
		{/if}
		<div class="card build" data-testid="profile-card">
			<div class="what">
				<strong>Profile built {#if record.profile_updated_at}<RelativeTime iso={record.profile_updated_at} />{/if}</strong>
				<span class="meta">
					From {plural(sitesWithFacts, 'site')} with facts · {anchorCount === 0
						? 'no anchors'
						: `matched to ${plural(anchorCount, 'anchor')}`}{record.profile?.completeness === 'partial'
						? ' · some sources could not be used (see the notes)'
						: ''}
				</span>
			</div>
			{#if build}
				<button type="button" disabled={build.running} onclick={build.onAnchors}
					><Icon name="shield" />Anchors{#if build.anchorCount > 0}{' '}<span class="count">{build.anchorCount}</span>{/if}</button
				>
				<button type="button" disabled={build.running} onclick={() => build.onBuild(true)}><Icon name="refresh-cw" />Rebuild</button>
			{:else}
				<DisabledAction label="Anchors" icon="shield" shortcut="A" reason={REASONS.anchors} />
				<DisabledAction label="Rebuild" icon="refresh-cw" shortcut="B" reason={REASONS.build} />
			{/if}
		</div>
	{:else if card === 'no-model'}
		<div class="card empty" data-testid="profile-card">
			<EmptyState
				icon="cpu"
				text="Profiles need a local model"
				note="The model runs on your own PC. Nothing is sent anywhere else. Your {plural(
					record.accounts_found,
					'found account is',
					'found accounts are'
				)} already saved and stay useful without it."
			>
				{#snippet action()}
					<button type="button" class="primary" onclick={() => void goto(to('/settings/model'))}><Icon name="cpu" />Set up a model</button>
					<button type="button" class="ghost" onclick={() => onShowAccounts?.()}>See the accounts</button>
				{/snippet}
			</EmptyState>
		</div>
	{:else if card === 'no-evidence'}
		<div class="card empty" data-testid="profile-card">
			<EmptyState
				icon="radar"
				text="Scan with analysis to build a profile"
				note={person
					? 'None of the stored pages gave a fact about this person yet. Open one of the usernames above and scan it again with analysis on.'
					: 'None of the stored pages gave a fact about this person yet. Scanning again with analysis on reads fresh ones.'}
			>
				{#snippet action()}
					{#if !person}
						<button type="button" class="primary" onclick={scanAgain}><Icon name="refresh-cw" />Scan again</button>
					{/if}
				{/snippet}
			</EmptyState>
		</div>
	{:else}
		<div class="card empty" data-testid="profile-card">
			<EmptyState
				icon="user"
				text="No profile yet"
				note="A profile merges the facts found {person ? 'for every username' : 'on each site'} into one view, with where every fact came from.{summary &&
				summary.withFacts > 0
					? ` ${plural(summary.withFacts, 'site has', 'sites have')} facts ready to merge.`
					: ''}"
			>
				{#snippet action()}
					{#if build}
						<button type="button" class="primary" disabled={build.running} onclick={() => build.onBuild(false)}
							><Icon name="play" />Build profile</button
						>
						<button type="button" disabled={build.running} onclick={build.onAnchors}
							><Icon name="shield" />{build.anchorCount > 0 ? `Anchors (${build.anchorCount})` : 'Add anchors first'}</button
						>
					{:else}
						<DisabledAction label="Build profile" icon="play" shortcut="B" primary reason={REASONS.build} />
						<DisabledAction label="Add anchors first" icon="shield" reason={REASONS.anchors} />
					{/if}
				{/snippet}
			</EmptyState>
		</div>
	{/if}

	{#if !build?.live}
		{#if corrector}<CorrectionsList {corrector} />{/if}
		{#if record.profile}
			<ProfileView profile={record.profile} {facts} {record} {corrector} bind:allSources bind:notesOpen />
		{/if}
	{/if}
</div>

<style>
	.profile-section {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-width: 0;
	}
	.card {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-3) var(--s-4);
	}
	.card.empty {
		padding: var(--s-6) var(--s-4);
	}
	.build {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3) var(--s-4);
	}
	.what {
		flex: 1;
		min-width: 14rem;
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.count {
		font: 500 var(--t-label) / 1 var(--font-mono);
		color: var(--primary);
	}
</style>
