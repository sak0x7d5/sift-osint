<!--
  One person: the usernames they are made of, then the same three tabs a
  username's record has (Profile, Accounts, Evidence), over every linked
  username at once. The profile is the person's own: built from all of the
  usernames' stored pages, never replacing a username's profile. Keys are the
  record's (B, F, S, V, Ctrl+R, Ctrl+arrows, Delete, Esc).
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { personHref, recordHref, routeUrl, to } from '#lib/route.ts';
	import { deletePerson, getPerson, getPersonExtractions, toAppError } from '#lib/api/client.ts';
	import type { AppError, PersonView, SiteExtraction } from '#lib/api/types.ts';
	import { pauseBanner } from '#lib/ai/quota.ts';
	import { configuredModelKey } from '#lib/ai/providers.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import { BuildPage, builds } from '#lib/build.svelte.ts';
	import { NO_CORRECTIONS } from '#lib/corrections.ts';
	import { Corrector } from '#lib/corrector.svelte.ts';
	import { run } from '#lib/run/run.svelte.ts';
	import AiPausedBanner from '#lib/components/AiPausedBanner.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import ExtractionsSection from '#lib/components/library/ExtractionsSection.svelte';
	import ProfileSection from '#lib/components/library/ProfileSection.svelte';
	import SitesSection from '#lib/components/library/SitesSection.svelte';
	import PersonDialog from '#lib/components/people/PersonDialog.svelte';
	import PersonHeader from '#lib/components/people/PersonHeader.svelte';
	import RenameDialog from '#lib/components/people/RenameDialog.svelte';
	import { removeFromPerson } from '#lib/components/people/actions.ts';
	import BuildDialogs from '#lib/components/record/BuildDialogs.svelte';
	import { copyText } from '#lib/components/record/actions.ts';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import Callout from '#lib/components/ui/Callout.svelte';
	import EmptyState from '#lib/components/ui/EmptyState.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import Tabs, { type TabItem } from '#lib/components/ui/Tabs.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import Icon from '#lib/icons/Icon.svelte';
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

	const tabPrefix = uniquePrefix('person-tabs');
	const name = $derived(page.params.name ?? '');

	let view = $state.raw<PersonView | null>(null);
	let loadError = $state<AppError | null>(null);
	let extractions = $state.raw<SiteExtraction[] | null>(null);
	let extractionsError = $state<AppError | null>(null);
	let shown: ReadonlySet<FilterKind> = $state.raw(FOUND_ONLY);
	let allSources = $state(false);
	let notesOpen = $state(false);
	let dialog: 'add' | 'rename' | 'delete' | null = $state(null);
	let deleting = $state(false);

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
		usernames: view?.usernames.map((linked) => linked.username) ?? [],
		corrections: view?.corrections ?? NO_CORRECTIONS,
		profile: record?.profile ?? null,
		reload: () => loadPerson(name)
	}));
	const build = new BuildPage(
		() => ({ kind: 'person', name }),
		() => record
	);
	const paused = $derived(build.paused(countsKnown));
	const pausedBanner = $derived(
		paused ? pauseBanner(true, paused.pending, builds.quota, { cause: paused.cause, running: run.running }) : null
	);

	async function loadPerson(wanted: string) {
		try {
			const next = await getPerson(wanted);
			if (wanted !== name) return; // a newer navigation won
			view = next;
			loadError = null;
		} catch (error) {
			if (wanted === name) loadError = toAppError(error);
		}
	}

	async function load(wanted: string) {
		extractionsError = null;
		await Promise.all([
			loadPerson(wanted),
			getPersonExtractions(wanted)
				.then((next) => {
					if (wanted === name) extractions = next;
				})
				.catch((error) => {
					if (wanted === name) extractionsError = toAppError(error);
				})
		]);
		if (wanted === name) build.settle();
	}

	$effect(() => {
		const wanted = name;
		view = null;
		loadError = null;
		extractions = null;
		shown = FOUND_ONLY;
		void load(wanted);
	});

	// A build that ended (this person's, or a username's whose pages it read).
	let seen = builds.ended;
	$effect(() => {
		if (builds.ended === seen) return;
		seen = builds.ended;
		void load(name);
	});

	function show(next: Section) {
		void goto(personHref(name, next), { replace: true, reset: false });
	}

	async function confirmDelete() {
		if (deleting) return;
		deleting = true;
		try {
			const kept = await deletePerson(name);
			dialog = null;
			toasts.show('success', `Deleted ${name}. ${plural(kept.length, 'username')} kept, with every scan.`);
			await goto(to('/people'));
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', `${name} was not deleted: ${e.message}`, e.detail);
		} finally {
			deleting = false;
		}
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
				void load(name).then(() => toasts.show('info', 'Person reloaded.'));
			} else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
				if (!record || isTyping(event.target)) return;
				event.preventDefault();
				show(stepSection(section, event.key === 'ArrowRight' ? 1 : -1));
			}
			return;
		}
		if (event.altKey || event.metaKey || isTyping(event.target) || !record || dialog !== null) return;
		if (event.key === 'Delete' && !build.running) {
			event.preventDefault();
			dialog = 'delete';
		} else if (key === 'f' && section === 'accounts') {
			event.preventDefault();
			shown = flipFoundOnly(shown, kindCounts(record));
		} else if (key === 's' && section === 'profile' && record.profile) {
			event.preventDefault();
			allSources = !allSources;
		} else if (key === 'v' && section === 'profile' && record.profile) {
			event.preventDefault();
			notesOpen = !notesOpen;
		} else if (key === 'b' && build.available && record.sites_checked > 0) {
			event.preventDefault();
			if (section !== 'profile') show('profile');
			build.request();
		}
	}
</script>

<svelte:window onkeydown={onKeydown} />

<BuildDialogs {build} />
<PersonDialog
	open={dialog === 'add'}
	person={name}
	onClose={() => (dialog = null)}
	onDone={() => {
		dialog = null;
		void load(name);
	}}
/>
<RenameDialog
	open={dialog === 'rename'}
	{name}
	onClose={() => (dialog = null)}
	onDone={(next) => {
		dialog = null;
		void goto(personHref(next, section), { replace: true });
	}}
/>
<Dialog open={dialog === 'delete'} title={`Delete ${name}?`} onClose={() => (dialog = null)} initialFocus=".keep">
	<p class="ink2">
		This removes the group{#if hasProfile}{' '}and the profile built for it{/if}. The usernames, their scans and their own profiles stay in the
		Library.
	</p>
	{#snippet actions()}
		<button type="button" class="keep" onclick={() => (dialog = null)} disabled={deleting}>Keep it</button>
		<button type="button" class="danger" onclick={() => void confirmDelete()} disabled={deleting} aria-busy={deleting}
			><Icon name="trash" />{deleting ? 'Deleting…' : 'Delete'}</button
		>
	{/snippet}
</Dialog>

<section class="person">
	{#if loadError}
		<button type="button" class="ghost sm back" onclick={() => void goto(to('/people'))}><Icon name="chevron-left" />People</button>
		{#if loadError.code === 'not_found'}
			<div class="card">
				<EmptyState icon="users" text="There is no person called “{name}”" note="It was renamed or deleted. The usernames are still in the Library." />
			</div>
		{:else}
			<Callout tone="danger" alert title="This person could not be read" text={loadError.message}>
				{#if loadError.detail}<details><summary>Details</summary><p class="mono wrap-anywhere">{loadError.detail}</p></details>{/if}
				{#snippet action()}
					<button type="button" onclick={() => void load(name)}><Icon name="refresh-cw" />Retry</button>
				{/snippet}
			</Callout>
		{/if}
	{:else if !view || !record}
		<div class="loading" aria-busy="true">
			<Skeleton rows={3} label="Loading this person" />
			<Skeleton block />
			<Skeleton rows={8} />
		</div>
	{:else}
		<PersonHeader
			person={view}
			{record}
			{layout}
			{extractions}
			links={links.length}
			locked={build.running ? 'Not while the profile is being built.' : undefined}
			onBack={() => void goto(to('/people'))}
			onCopy={() => void copyText(links.join('\n'), `Copied ${plural(links.length, 'link')}.`)}
			onAdd={() => (dialog = 'add')}
			onOpen={(username) => void goto(recordHref(username))}
			onRemove={(username) => void removeFromPerson(name, username, () => void load(name))}
			onRename={() => (dialog = 'rename')}
			onDelete={() => (dialog = 'delete')}
		/>

		{#if view.usernames.length === 0}
			<div class="card">
				<EmptyState icon="link" text="No username yet" note="Add the usernames this person uses. Their accounts and facts then show here together.">
					{#snippet action()}
						<button type="button" class="primary" onclick={() => (dialog = 'add')}><Icon name="link" />Add usernames</button>
					{/snippet}
				</EmptyState>
			</div>
		{:else}
			{#if pausedBanner}
				<AiPausedBanner
					banner={pausedBanner}
					progress={null}
					onResume={() => build.run({ rebuild: false, resume: true })}
					onStop={() => build.stop()}
				/>
			{/if}
			<Tabs {tabs} selected={section} onSelect={(id) => show(id as Section)} label="Sections" idPrefix={tabPrefix} />
			<div class="panel" role="tabpanel" aria-labelledby={domId(tabPrefix, SECTIONS.indexOf(section))}>
				{#if section === 'accounts'}
					<SitesSection {record} {extractions} {corrector} bind:shown />
				{:else if section === 'evidence'}
					<ExtractionsSection
						{record}
						{extractions}
						error={extractionsError}
						configuredModel={configuredModelKey(app.status?.ai)}
						onRetry={() => void load(name)}
						{corrector}
					/>
				{:else}
					<ProfileSection
						{record}
						person
						outdated={view.profile_outdated}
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
	{/if}
</section>

<style>
	.person {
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
	.ink2 {
		margin: 0;
		color: var(--ink-2);
	}
	.mono {
		font-family: var(--font-mono);
	}
</style>
