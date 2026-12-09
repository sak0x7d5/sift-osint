<!--
  One username's record: the case header, then three tabs chosen
  by `?section=`: Profile, Accounts, Evidence (the old names `sites` and
  `extractions` still work). It opens on Profile when a profile is stored,
  else on Accounts. Viewing never writes; counts this build cannot work out
  are never shown as 0. Export is a menu of the CLI's formats; Delete (the ⋯
  menu, or the Delete key) asks first, then returns to the Library.
  Build profile / Rebuild (B) run `build_profile` as a job: Rebuild asks
  first ("This replaces the stored profile"), the anchors are seeded from
  the stored profile, Stop / Esc cancels it and the stored profile stays.
  A build whose page reading stopped because the hosted provider's daily
  allowance ran out (`ai_job_deferred { quota_exhausted }`) leaves an "AI
  paused" banner worded by the cause the engine reported; Resume AI runs the
  build again for the pages still waiting (without anchors on a hosted model,
  which cannot build an anchored profile), and is off while a scan runs or
  the allowance is known to be spent. Whatever a resume ends with, the
  waiting count is read again from the record.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to, recordHref, routeUrl } from '#lib/route.ts';
	import { page } from '$app/state';
	import { buildProfile, cancelJob, cloudQuota, dataSource, getExtractions, getRecord, listSites, toAppError } from '#lib/api/client.ts';
	import type { AnchorInput, AppError, CloudQuota, ExportFormat, RecordView, ScanEvent, SiteExtraction, SiteInfo } from '#lib/api/types.ts';
	import { pauseBanner, resumeAnchors, type QuotaCause } from '#lib/ai/quota.ts';
	import { run } from '#lib/run/run.svelte.ts';
	import AiPausedBanner from '#lib/components/AiPausedBanner.svelte';
	import AnchorsDialog from '#lib/components/AnchorsDialog.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import { configuredModelKey } from '#lib/ai/providers.ts';
	import { plural } from '#lib/format.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import CaseHeader from '#lib/components/record/CaseHeader.svelte';
	import { copyText, deleteRecord, exportAs, exportReason } from '#lib/components/record/actions.ts';
	import DeleteDialog from '#lib/components/library/DeleteDialog.svelte';
	import SitesSection from '#lib/components/library/SitesSection.svelte';
	import ExtractionsSection from '#lib/components/library/ExtractionsSection.svelte';
	import ProfileSection from '#lib/components/library/ProfileSection.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import EmptyState from '#lib/components/ui/EmptyState.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import Tabs, { type TabItem } from '#lib/components/ui/Tabs.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { profileLayout } from '#lib/profile.ts';
	import {
		FOUND_ONLY,
		SECTIONS,
		SECTION_LABELS,
		extractionSummary,
		flipFoundOnly,
		foundLinks,
		isTyping,
		kindCounts,
		sectionFrom,
		stepSection,
		type FilterKind,
		type Section
	} from '#lib/library.ts';

	const tabPrefix = uniquePrefix('record-tabs');
	const username = $derived(page.params.username ?? '');

	let view = $state.raw<RecordView | null>(null);
	let loadError = $state<AppError | null>(null);
	let extractions = $state.raw<SiteExtraction[] | null>(null);
	let extractionsError = $state<AppError | null>(null);
	let sites = $state.raw<SiteInfo[] | null>(null);
	let shown: ReadonlySet<FilterKind> = $state.raw(FOUND_ONLY);
	let allSources = $state(false);
	let notesOpen = $state(false);
	let deleteOpen = $state(false);
	let deleteBusy = $state(false);

	// ------------------------------------------------------- build_profile
	const canBuild = dataSource('build_profile') === 'engine';
	let building = $state(false);
	let buildJob = $state<string | null>(null);
	let buildProgress = $state<string | null>(null);
	let buildAnchors = $state<AnchorInput[]>([]);
	let anchorsOpen = $state(false);
	let rebuildConfirm = $state(false);
	// The last build's AI paused on the provider's allowance: pages left waiting.
	let paused = $state<{ pending: number; cause: QuotaCause | null } | null>(null);
	let quota = $state<CloudQuota | null>(null);
	const pausedBanner = $derived(
		paused && !building ? pauseBanner(true, paused.pending, quota, { cause: paused.cause, running: run.running }) : null
	);

	type BuildCounts = {
		scheduled: number;
		done: number;
		waiting: number;
		quota: boolean;
		cause: QuotaCause | null;
		/** Started from the banner's Resume AI. */
		resume: boolean;
	};

	/** After a build that paused or resumed: the waiting count as the
	 * database now says it, and whether the AI is still paused. */
	async function refreshPaused(counts: BuildCounts, outcome: 'completed' | 'interrupted' | 'failed', before: QuotaCause | null) {
		await loadRecord(username);
		const pending = record && countsKnown ? record.pending_analysis : counts.waiting;
		const still = counts.quota || (outcome !== 'completed' && pending > 0);
		paused = still ? { pending, cause: counts.quota ? counts.cause : before } : null;
		void loadQuota();
	}

	async function loadQuota() {
		try {
			quota = await cloudQuota();
		} catch {
			quota = null;
		}
	}

	const record = $derived(view?.record.known ? view.record : null);
	const countsKnown = $derived(view?.analysis_counts_known ?? false);
	const hasProfile = $derived(record !== null && (record.profile !== null || record.profile_unreadable));
	const section: Section = $derived(sectionFrom(routeUrl(page.url).searchParams.get('section'), hasProfile));
	const links = $derived(record ? foundLinks(record) : []);
	const layout = $derived(record?.profile ? profileLayout(record.profile) : null);
	const evidenceCount = $derived(extractions ? extractionSummary(extractions).withFacts : undefined);

	const tabs: TabItem[] = $derived(
		SECTIONS.map((id) => ({
			id,
			label: SECTION_LABELS[id],
			icon: id === 'profile' ? 'user' : id === 'accounts' ? 'globe' : 'file-text',
			count: id === 'accounts' ? (record?.accounts_found ?? undefined) : id === 'evidence' ? evidenceCount : undefined
		}))
	);

	async function loadRecord(name: string) {
		try {
			const next = await getRecord(name);
			if (name !== username) return; // a newer navigation won
			view = next;
			loadError = null;
		} catch (error) {
			if (name === username) loadError = error as AppError;
		}
	}

	async function loadExtractions(name: string) {
		extractionsError = null;
		try {
			const next = await getExtractions(name);
			if (name === username) extractions = next;
		} catch (error) {
			if (name === username) extractionsError = error as AppError;
		}
	}

	function load(name: string) {
		return Promise.all([loadRecord(name), loadExtractions(name)]);
	}

	// The anchors start as the stored profile's (a trust other than
	// `context` is kept as the engine reads it: `strong:email`).
	$effect(() => {
		const stored = record?.profile?.anchors ?? [];
		buildAnchors = stored.map((a) => ({ field: a.trust === 'context' ? a.field : `${a.trust}:${a.field}`, value: a.value }));
	});

	function requestBuild() {
		if (!record || building || !canBuild) return;
		if (record.profile || record.profile_unreadable) rebuildConfirm = true;
		else void runBuild(false);
	}

	function onBuildEvent(event: ScanEvent, counts: BuildCounts, before: QuotaCause | null) {
		switch (event.type) {
			case 'ai_model':
				if (event.state === 'starting') buildProgress = 'Starting the model…';
				return;
			case 'ai_job_scheduled':
				counts.scheduled += 1;
				buildProgress = `Reading stored pages: ${counts.done} of ${counts.scheduled}`;
				return;
			case 'ai_job_finished':
			case 'ai_job_failed':
			case 'ai_job_deferred':
				counts.done += 1;
				if (event.type !== 'ai_job_finished') counts.waiting += 1;
				if (event.type === 'ai_job_deferred' && event.reason === 'quota_exhausted') {
					counts.quota = true;
					counts.cause = counts.cause ?? event.cause ?? null;
				}
				buildProgress = `Reading stored pages: ${counts.done} of ${counts.scheduled}`;
				return;
			case 'synthesis_started':
				buildProgress = 'Merging the facts…';
				return;
			case 'run_finished':
				building = false;
				buildJob = null;
				buildProgress = null;
				if (counts.quota || counts.resume) void refreshPaused(counts, event.outcome, before);
				if (event.outcome === 'completed') {
					toasts.show('success', 'Profile built.');
					void Promise.all([load(username), app.refreshStatus()]);
				} else if (event.outcome === 'interrupted') {
					toasts.show('info', 'Build stopped. The stored profile is unchanged.');
				} else {
					toasts.show('error', `The profile was not built: ${event.error?.message ?? 'the build failed'}`, event.error?.detail);
				}
				return;
		}
	}

	async function runBuild(rebuild: boolean, resume = false) {
		rebuildConfirm = false;
		if (!record || building) return;
		building = true;
		buildProgress = null;
		const before = paused?.cause ?? null;
		const counts: BuildCounts = { scheduled: 0, done: 0, waiting: 0, quota: false, cause: null, resume };
		// A hosted model cannot build an anchored profile: a resume there reads
		// the pages and merges without anchors rather than end failed.
		const anchors = resume ? resumeAnchors(buildAnchors, app.status?.ai.is_cloud ?? false) : buildAnchors;
		try {
			const started = await buildProfile(
				{ username: record.username, anchors, rebuild, analyse_pending: true, diagnostics: false },
				(event) => onBuildEvent(event, counts, before)
			);
			if (building) buildJob = started.job_id;
		} catch (error) {
			building = false;
			const e = toAppError(error);
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'error', e.message, e.detail);
		}
	}

	function stopBuild() {
		if (buildJob) void cancelJob(buildJob).catch(() => {});
	}

	const storedAnchorCount = $derived(record?.profile?.anchors.length ?? 0);

	$effect(() => {
		const name = username;
		view = null;
		loadError = null;
		extractions = null;
		paused = null;
		shown = FOUND_ONLY;
		void load(name);
	});

	// The manifest's categories, once per visit; a failure only hides the column.
	$effect(() => {
		listSites()
			.then((list) => (sites = list))
			.catch(() => (sites = null));
	});

	function show(next: Section) {
		void goto(recordHref(username, next), { replace: true, reset: false });
	}

	function scanAgain() {
		void goto(to(`/scan?username=${encodeURIComponent(username)}`));
	}

	async function doExport(format: ExportFormat) {
		const reason = exportReason(format, countsKnown);
		if (reason) {
			toasts.show('info', reason);
			return;
		}
		await exportAs(username, format);
	}

	async function confirmDelete() {
		if (!record || deleteBusy) return;
		deleteBusy = true;
		const gone = await deleteRecord(record.username);
		deleteBusy = false;
		deleteOpen = false;
		if (gone) {
			void app.refreshStatus();
			await goto(to('/library'));
		}
	}

	function copyLinks() {
		void copyText(links.join('\n'), `Copied ${links.length} ${links.length === 1 ? 'link' : 'links'}.`);
	}

	function onKeydown(event: KeyboardEvent) {
		const key = event.key.toLowerCase();
		if (event.key === 'Escape' && building && !anchorsOpen && !rebuildConfirm) {
			event.preventDefault();
			stopBuild();
			return;
		}
		if (event.ctrlKey && !event.altKey && !event.metaKey) {
			if (key === 'r') {
				event.preventDefault();
				void Promise.all([load(username), app.refreshStatus()]).then(() => toasts.show('info', 'Record reloaded.'));
			} else if (key === 'e' && record) {
				event.preventDefault();
				void doExport('json');
			} else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
				if (!record || isTyping(event.target)) return;
				event.preventDefault();
				show(stepSection(section, event.key === 'ArrowRight' ? 1 : -1));
			}
			return;
		}
		if (event.altKey || event.metaKey || isTyping(event.target) || !record) return;
		if (event.key === 'Delete') {
			event.preventDefault();
			if (!deleteOpen) deleteOpen = true;
		} else if (key === 'f' && section === 'accounts') {
			event.preventDefault();
			shown = flipFoundOnly(shown, kindCounts(record));
		} else if (key === 's' && section === 'profile' && record.profile) {
			event.preventDefault();
			allSources = !allSources;
		} else if (key === 'v' && section === 'profile' && record.profile) {
			event.preventDefault();
			notesOpen = !notesOpen;
		} else if (key === 'b' && canBuild && !deleteOpen) {
			event.preventDefault();
			if (section !== 'profile') show('profile');
			requestBuild();
		}
	}
</script>

<svelte:window onkeydown={onKeydown} />

<DeleteDialog record={deleteOpen ? record : null} busy={deleteBusy} onKeep={() => (deleteOpen = false)} onDelete={() => void confirmDelete()} />

<AnchorsDialog
	open={anchorsOpen}
	anchors={buildAnchors}
	scope="this profile"
	onDone={(next) => {
		buildAnchors = next;
		anchorsOpen = false;
	}}
	onCancel={() => (anchorsOpen = false)}
/>

<Dialog open={rebuildConfirm} title="Rebuild the profile?" onClose={() => (rebuildConfirm = false)} initialFocus=".keep">
	<p class="lead">This replaces the stored profile.</p>
	<p class="meta">It is built again from the facts already saved, and from stored pages still waiting to be read. Nothing is fetched from the sites.</p>
	{#if storedAnchorCount > 0 && buildAnchors.length === 0}
		<Callout
			tone="caution"
			title="The stored profile used anchors"
			text={`It was matched to ${plural(storedAnchorCount, 'anchor')}. None are set now, so the rebuilt profile will not separate people who share this name.`}
		/>
	{/if}
	{#snippet actions()}
		<button type="button" class="keep" onclick={() => (rebuildConfirm = false)}>Cancel</button>
		<button type="button" class="primary" onclick={() => void runBuild(true)}>Rebuild</button>
	{/snippet}
</Dialog>

<section class="record">
	{#if loadError}
		<button type="button" class="ghost sm back" onclick={() => void goto(to('/library'))}><Icon name="chevron-left" />Library</button>
		<Callout tone="danger" alert title="The record could not be read" text={loadError.message}>
			{#if loadError.detail}<details><summary>Details</summary><p class="mono wrap-anywhere">{loadError.detail}</p></details>{/if}
			{#snippet action()}
				<button type="button" onclick={() => void load(username)}><Icon name="refresh-cw" />Retry</button>
			{/snippet}
		</Callout>
	{:else if !view}
		<div class="loading" aria-busy="true">
			<Skeleton rows={3} label="Loading the record" />
			<Skeleton block />
			<Skeleton rows={8} />
		</div>
	{:else if !record}
		<button type="button" class="ghost sm back" onclick={() => void goto(to('/library'))}><Icon name="chevron-left" />Library</button>
		<div class="card">
			<EmptyState
				icon="search"
				text="Nothing stored for “{username}”"
				note="This username has not been scanned, or its record was deleted."
			>
				{#snippet action()}
					<button type="button" class="primary" onclick={scanAgain}><Icon name="radar" />Scan this username</button>
				{/snippet}
			</EmptyState>
		</div>
	{:else}
		<CaseHeader
			{record}
			{countsKnown}
			{layout}
			{extractions}
			links={links.length}
			onScan={scanAgain}
			onCopy={copyLinks}
			onExport={(format) => void doExport(format)}
			onDelete={() => (deleteOpen = true)}
			onBack={() => void goto(to('/library'))}
		/>

		{#if pausedBanner}
			<AiPausedBanner banner={pausedBanner} progress={null} onResume={() => void runBuild(false, true)} onStop={stopBuild} />
		{/if}

		<Tabs {tabs} selected={section} onSelect={(id) => show(id as Section)} label="Sections" idPrefix={tabPrefix} />

		<div class="panel" role="tabpanel" aria-labelledby={domId(tabPrefix, SECTIONS.indexOf(section))}>
			{#if section === 'accounts'}
				<SitesSection {record} {extractions} {sites} bind:shown />
			{:else if section === 'evidence'}
				<ExtractionsSection
					{record}
					{extractions}
					error={extractionsError}
					configuredModel={configuredModelKey(app.status?.ai)}
					onRetry={() => void loadExtractions(username)}
				/>
			{:else}
				<ProfileSection
					{record}
					{countsKnown}
					aiConfigured={app.status?.ai.configured ?? false}
					{extractions}
					bind:allSources
					bind:notesOpen
					onShowAccounts={() => show('accounts')}
					build={canBuild
						? {
								running: building,
								anchorCount: buildAnchors.length,
								onBuild: (rebuild) => (rebuild ? (rebuildConfirm = true) : void runBuild(false)),
								onAnchors: () => (anchorsOpen = true),
								onStop: stopBuild,
								progress: buildProgress
							}
						: undefined}
				/>
			{/if}
		</div>
	{/if}
</section>

<style>
	.record {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-height: 100%;
	}
	.back {
		align-self: flex-start;
		color: var(--ink-2);
		padding-left: 0;
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.card {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-6) var(--s-4);
	}
	.panel {
		flex: 1;
		min-height: 24rem;
		display: flex;
		flex-direction: column;
	}
	.panel > :global(*) {
		flex: 1;
	}
	.mono {
		font-family: var(--font-mono);
	}
	.lead {
		margin: 0;
		font-weight: 600;
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
