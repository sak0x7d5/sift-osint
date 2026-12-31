<!--
  Record > Profile: what the profile was checked against, then the stored
  profile as a dossier. Viewing never writes. Build and Rebuild run through
  `build` (the record screen owns the job, the dialog and the known facts);
  without it (a plain browser) they are real controls, disabled with the
  reason.

  Card states: no evidence -> scan with analysis; evidence but no profile ->
  "What do you already know?" and Build; profile -> what it was checked
  against and Rebuild, or, when nothing was checked, a caution with the way to
  check it. Plus the unreadable profile (danger callout + Rebuild) and no
  model set up.

  While a build runs its live view stands in for all of that. With a
  `corrector` the profile can be corrected, during a build too.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import KnownFacts from '../KnownFacts.svelte';
	import NeedsLocalModel from '../record/NeedsLocalModel.svelte';
	import ProfileView from '../ProfileView.svelte';
	import Callout from '../ui/Callout.svelte';
	import EmptyState from '../ui/EmptyState.svelte';
	import RelativeTime from '../ui/RelativeTime.svelte';
	import CorrectionsList from '../record/CorrectionsList.svelte';
	import DisabledAction from '../record/DisabledAction.svelte';
	import LiveProfile from '../record/LiveProfile.svelte';
	import { REASONS } from '../record/actions.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { AnchorInput, SiteExtraction } from '#lib/api/types.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import type { LiveBuild } from '#lib/live-profile.ts';
	import { knownLabel, suggestKnown } from '#lib/ai/anchors.ts';
	import { plural } from '#lib/format.ts';
	import { profileLayout, sourceName } from '#lib/profile.ts';
	import { extractionSummary, sourceRail, type KnownRecord } from '#lib/library.ts';

	export type BuildControls = {
		/** A build is running for this record. */
		running: boolean;
		/** What the user knows, for the next build. */
		facts: readonly AnchorInput[];
		onFacts: (facts: AnchorInput[]) => void;
		/** A model that can check accounts against them is set up. */
		canCheck: boolean;
		/** First build (false) or Rebuild (true; the screen asks first). */
		onBuild: (rebuild: boolean) => void;
		onStop: () => void;
		/** The profile being built; null when none is. */
		live: LiveBuild | null;
	};

	let {
		record,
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

	const sitesWithFacts = $derived.by(() => {
		if (!record.profile) return 0;
		const profile = record.profile;
		return sourceRail(profile, profileLayout(profile)).length;
	});
	const checkedAgainst = $derived(record.profile?.mode === 'anchored' ? record.profile.anchors : []);

	let typed = $state(false);
	let known: { commit: () => AnchorInput[] | null } | undefined = $state();
	const usernames = $derived(
		person ? [...new Set(record.accounts.flatMap((account) => (account.username === undefined ? [] : [account.username])))] : [record.username]
	);
	const suggestions = $derived(suggestKnown(extractions ?? [], usernames, build?.facts ?? []));
	const checked = $derived((build?.canCheck ?? false) && ((build?.facts.length ?? 0) > 0 || typed));

	function buildFirst() {
		if (!build) return;
		if (build.canCheck) {
			const next = known?.commit() ?? null;
			if (!next) return;
			build.onFacts(next);
		}
		build.onBuild(false);
	}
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
		{#if record.profile && checkedAgainst.length === 0}
			<div data-testid="profile-card">
				<Callout
					tone="caution"
					title="Nobody checked whose accounts these are"
					text="Strangers can use the same {person ? 'usernames' : 'username'}. Give one thing you are sure of, and sift checks every account against it."
				>
					{#snippet action()}
						{#if build}
							<button type="button" class="primary" disabled={build.running} onclick={() => build.onBuild(true)}
								><Icon name="shield" />Check the accounts</button
							>
						{:else}
							<DisabledAction label="Check the accounts" icon="shield" reason={REASONS.build} />
						{/if}
					{/snippet}
				</Callout>
			</div>
		{:else}
			<div class="against" data-testid="profile-card">
				<span class="label">Checked against</span>
				<ul data-testid="checked-against">
					{#each checkedAgainst as fact, i (i)}
						<li>
							<span class="meta">{knownLabel(String(fact.field))}</span>
							<span class="wrap-anywhere" data-testid="anchor-value">{fact.value}</span>
						</li>
					{/each}
				</ul>
				{#if build}
					<button type="button" disabled={build.running} onclick={() => build.onBuild(true)}><Icon name="refresh-cw" />Rebuild</button>
				{:else}
					<DisabledAction label="Rebuild" icon="refresh-cw" shortcut="B" reason={REASONS.build} />
				{/if}
			</div>
		{/if}
	{:else if card === 'no-model'}
		<div class="card empty" data-testid="profile-card">
			<EmptyState
				icon="cpu"
				text="A profile needs an AI model to read the pages"
				note="Your {plural(
					record.accounts_found,
					'found account is',
					'found accounts are'
				)} saved and stay useful without one."
			>
				{#snippet action()}
					<button type="button" class="primary" onclick={() => void goto(to('/settings?group=ai'))}><Icon name="cpu" />Set up a model</button>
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
		<div class="card start" data-testid="profile-card">
			<h2>What do you already know?</h2>
			<p>
				{person ? 'These usernames' : 'This username'} may belong to more than one person. Give at least one thing you are sure of, and sift checks every
				account against it.
			</p>
			{#if !build}
				<div class="row"><DisabledAction label="Build profile" icon="play" shortcut="B" primary reason={REASONS.build} /></div>
			{:else}
				{#if build.canCheck}
					<KnownFacts bind:this={known} bind:typed facts={build.facts} onChange={build.onFacts} {suggestions} />
				{:else}
					<NeedsLocalModel />
				{/if}
				<div class="row">
					<button type="button" class:primary={checked} disabled={build.running} onclick={buildFirst}
						><Icon name="play" />{checked ? 'Check accounts and build' : 'Build without checking'}</button
					>
					{#if summary && summary.withFacts > 0}<span class="meta">{plural(summary.withFacts, 'page has', 'pages have')} facts ready.</span>{/if}
				</div>
			{/if}
		</div>
	{/if}

	{#if !build?.live}
		{#if corrector}<CorrectionsList {corrector} />{/if}
		{#if record.profile}
			<ProfileView profile={record.profile} {record} {corrector} bind:allSources bind:notesOpen />
			<p class="meta">
				Built {#if record.profile_updated_at}<RelativeTime iso={record.profile_updated_at} />{/if} from {plural(sitesWithFacts, 'site')} with facts{record
					.profile.completeness === 'partial'
					? '; some pages could not be used (see the notes)'
					: ''}.
			</p>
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
	.start {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		max-width: 46rem;
		padding: var(--s-5);
	}
	.start h2 {
		margin: 0;
		font: 600 var(--t-title) / 1.25 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-1);
	}
	p {
		margin: 0;
		max-width: 70ch;
	}
	.start > p {
		margin-top: calc(-1 * var(--s-3));
		color: var(--ink-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3);
	}
	.against {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2) var(--s-4);
	}
	.against ul {
		flex: 1;
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-4);
		margin: 0;
		padding: 0;
		list-style: none;
		min-width: 12rem;
	}
	.against li {
		display: inline-flex;
		align-items: baseline;
		gap: var(--s-2);
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
