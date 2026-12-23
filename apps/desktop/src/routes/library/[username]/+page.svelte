<!--
  One username's record: the case header, then three tabs chosen
  by `?section=`: Profile, Accounts, Evidence (the old names `sites` and
  `extractions` still work). It opens on Profile when a profile is stored,
  else on Accounts. Viewing never writes; counts this build cannot work out
  are never shown as 0. Export is a menu of the CLI's formats; Delete (the ⋯
  menu, or the Delete key) asks first, then returns to the Library.
  Build profile / Rebuild (B) run `build_profile` as a job (build.svelte.ts,
  so a build goes on while another screen is open): Rebuild asks first ("This
  replaces the stored profile"), the anchors are seeded from the stored
  profile, Stop / Esc cancels it and the stored profile stays.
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
	import { to, personHref, recordHref, routeUrl } from '#lib/route.ts';
	import { page } from '$app/state';
	import { getExtractions, getRecord, listSites } from '#lib/api/client.ts';
	import type { AppError, ExportFormat, RecordView, SiteExtraction, SiteInfo } from '#lib/api/types.ts';
	import { pauseBanner } from '#lib/ai/quota.ts';
	import { BuildPage, builds } from '#lib/build.svelte.ts';
	import { NO_CORRECTIONS } from '#lib/corrections.ts';
	import { Corrector } from '#lib/corrector.svelte.ts';
	import { run } from '#lib/run/run.svelte.ts';
	import AiPausedBanner from '#lib/components/AiPausedBanner.svelte';
	import { configuredModelKey } from '#lib/ai/providers.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import AddToPersonDialog from '#lib/components/people/AddToPersonDialog.svelte';
	import { removeFromPerson } from '#lib/components/people/actions.ts';
	import BuildDialogs from '#lib/components/record/BuildDialogs.svelte';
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
	/** "Who is this?": the dialog that adds the username to a person. */
	let linking = $state(false);

	const record = $derived(view?.record.known ? view.record : null);
	const countsKnown = $derived(view?.analysis_counts_known ?? false);
	const hasProfile = $derived(record !== null && (record.profile !== null || record.profile_unreadable));
	const section: Section = $derived(sectionFrom(routeUrl(page.url).searchParams.get('section'), hasProfile));
	const links = $derived(record ? foundLinks(record, view?.corrections) : []);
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

	const corrector = new Corrector(() => ({
		usernames: [username],
		corrections: view?.corrections ?? NO_CORRECTIONS,
		profile: record?.profile ?? null,
		reload: () => loadRecord(username)
	}));
	const build = new BuildPage(
		() => ({ kind: 'username', name: username }),
		() => record
	);
	const paused = $derived(build.paused(countsKnown));
	const pausedBanner = $derived(
		paused ? pauseBanner(true, paused.pending, builds.quota, { cause: paused.cause, running: run.running }) : null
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
		return Promise.all([loadRecord(name), loadExtractions(name)]).then(() => {
			if (name === username) build.settle();
		});
	}

	$effect(() => {
		const name = username;
		view = null;
		loadError = null;
		extractions = null;
		shown = FOUND_ONLY;
		void load(name);
	});

	// A build that ended: this record's, or a person's that read its pages.
	let seen = builds.ended;
	$effect(() => {
		if (builds.ended === seen) return;
		seen = builds.ended;
		void load(username);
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
		if (event.key === 'Escape' && build.running && !build.anchorsOpen && !build.confirmOpen) {
			event.preventDefault();
			build.stop();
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
		if (event.altKey || event.metaKey || isTyping(event.target) || !record || linking) return;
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
		} else if (key === 'b' && build.available && !deleteOpen) {
			event.preventDefault();
			if (section !== 'profile') show('profile');
			build.request();
		}
	}
</script>

<svelte:window onkeydown={onKeydown} />

<DeleteDialog record={deleteOpen ? record : null} busy={deleteBusy} onKeep={() => (deleteOpen = false)} onDelete={() => void confirmDelete()} />

<BuildDialogs {build} />
<AddToPersonDialog username={linking ? username : null} onClose={() => (linking = false)} onChanged={() => void loadRecord(username)} />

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
			person={view.person}
			onPerson={(name) => void goto(personHref(name))}
			onLink={() => (linking = true)}
			onUnlink={(name) => void removeFromPerson(name, username, () => void loadRecord(username))}
			onScan={scanAgain}
			onCopy={copyLinks}
			onExport={(format) => void doExport(format)}
			onDelete={() => (deleteOpen = true)}
			onBack={() => void goto(to('/library'))}
		/>

		{#if pausedBanner}
			<AiPausedBanner banner={pausedBanner} progress={null} onResume={() => build.run({ rebuild: false, resume: true })} onStop={() => build.stop()} />
		{/if}

		<Tabs {tabs} selected={section} onSelect={(id) => show(id as Section)} label="Sections" idPrefix={tabPrefix} />

		<div class="panel" role="tabpanel" aria-labelledby={domId(tabPrefix, SECTIONS.indexOf(section))}>
			{#if section === 'accounts'}
				<SitesSection {record} {extractions} {sites} {corrector} bind:shown />
			{:else if section === 'evidence'}
				<ExtractionsSection
					{record}
					{extractions}
					error={extractionsError}
					configuredModel={configuredModelKey(app.status?.ai)}
					onRetry={() => void loadExtractions(username)}
					{corrector}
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
					build={build.available
						? {
								running: build.running,
								anchorCount: build.anchors.length,
								onBuild: (rebuild) => (rebuild ? (build.confirmOpen = true) : build.run({ rebuild: false })),
								onAnchors: () => (build.anchorsOpen = true),
								onStop: () => build.stop(),
								live: build.live
							}
						: undefined}
					{corrector}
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
</style>
