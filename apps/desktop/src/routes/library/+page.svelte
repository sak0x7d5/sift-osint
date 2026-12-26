<!--
  Library: every username in the database (`list_cases`), what they add up
  to, and a preview of the selected one. The one write is Delete (the Delete
  key or the preview's Delete…), which asks first. A missing database is the
  normal first run: the empty state, not an error.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to, personHref, recordHref } from '#lib/route.ts';
	import { getRecord, listCases, revealPath } from '#lib/api/client.ts';
	import type { AppError, CaseSummary, LevelFact } from '#lib/api/types.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import AddToPersonDialog from '#lib/components/people/AddToPersonDialog.svelte';
	import UsernameTable from '#lib/components/library/UsernameTable.svelte';
	import CasePreview from '#lib/components/library/CasePreview.svelte';
	import LibraryOverview from '#lib/components/library/LibraryOverview.svelte';
	import ConnectionsEntry from '#lib/components/connections/ConnectionsEntry.svelte';
	import { librarySession } from '#lib/components/library/session.svelte.ts';
	import { deleteRecord } from '#lib/components/record/actions.ts';
	import DeleteDialog from '#lib/components/library/DeleteDialog.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import EmptyState from '#lib/components/ui/EmptyState.svelte';
	import KeyHint from '#lib/components/ui/KeyHint.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { plural } from '#lib/format.ts';
	import {
		CASE_SORTS,
		isTyping,
		libraryOverview,
		shownCases,
		type KnownRecord
	} from '#lib/library.ts';

	let cases: CaseSummary[] = $state.raw([]);
	let loadError: AppError | null = $state(null);
	let loaded = $state(false);
	let filter = $state('');
	let startName = $state('');
	let selected: string | null = $state(null);
	let wide = $state(false);
	/** null = loading, undefined = could not be read. */
	let preview: KnownRecord | null | undefined = $state.raw(null);
	/** The previewed profile's facts. */
	let previewFacts: readonly LevelFact[] = $state.raw([]);
	/** The record the delete dialog asks about; null = closed. */
	let deleting: KnownRecord | null = $state.raw(null);
	let deleteBusy = $state(false);
	/** The username being added to a person; null = closed. */
	let linking: string | null = $state(null);

	const shown = $derived(shownCases(cases, filter, librarySession.sort));
	const overview = $derived(libraryOverview(cases));
	const selectedCase = $derived(shown.find((c) => c.username === selected) ?? null);
	const dbPath = $derived(app.status?.paths.database ?? '');

	async function load() {
		try {
			cases = await listCases();
			loadError = null;
		} catch (error) {
			loadError = error as AppError;
		} finally {
			loaded = true;
		}
	}

	$effect(() => {
		void load();
	});

	// The preview panel exists from 1200 px; below that nothing is fetched for it.
	$effect(() => {
		if (typeof window.matchMedia !== 'function') return;
		const query = window.matchMedia('(min-width: 1200px)');
		wide = query.matches;
		const onChange = () => (wide = query.matches);
		query.addEventListener('change', onChange);
		return () => query.removeEventListener('change', onChange);
	});

	// Selection -> the record, debounced so arrowing through rows does not
	// read every record on the way.
	$effect(() => {
		const name = selectedCase?.username;
		if (!wide || !name) return;
		preview = null;
		let live = true;
		const timer = setTimeout(() => {
			getRecord(name)
				.then((view) => {
					if (!live) return;
					preview = view.record.known ? view.record : undefined;
					previewFacts = view.facts;
				})
				.catch(() => {
					if (live) preview = undefined;
				});
		}, 180);
		return () => {
			live = false;
			clearTimeout(timer);
		};
	});

	function open(row: CaseSummary) {
		void goto(recordHref(row.username));
	}

	function startScan(event: SubmitEvent) {
		event.preventDefault();
		const name = startName.trim();
		void goto(name ? to(`/scan?username=${encodeURIComponent(name)}`) : to('/scan'));
	}

	/** Open the delete dialog for a case. It counts what goes from the stored
	 * record, so the record is read first (the preview's copy when it has one). */
	async function askDelete(name: string) {
		if (deleting || deleteBusy) return;
		if (preview && preview.username === name) {
			deleting = preview;
			return;
		}
		try {
			const view = await getRecord(name);
			if (view.record.known) deleting = view.record;
			else toasts.show('warning', `Nothing is stored for ${name}.`);
		} catch (error) {
			const e = error as AppError;
			toasts.show('error', e.message, e.detail);
		}
	}

	async function confirmDelete() {
		const target = deleting;
		if (!target || deleteBusy) return;
		deleteBusy = true;
		const gone = await deleteRecord(target.username);
		deleteBusy = false;
		deleting = null;
		if (gone) {
			if (selected === target.username) selected = null;
			await Promise.all([load(), app.refreshStatus()]);
		}
	}

	function reveal() {
		revealPath('database').catch((error: AppError) =>
			toasts.show(error.code === 'not_available_yet' ? 'info' : 'error', error.message, error.detail)
		);
	}

	function onKeydown(event: KeyboardEvent) {
		const key = event.key.toLowerCase();
		if (event.ctrlKey && !event.altKey && !event.metaKey && key === 'r') {
			event.preventDefault();
			void Promise.all([load(), app.refreshStatus()]).then(() => toasts.show('info', 'Library reloaded.'));
		} else if (event.key === 'Delete' && !isTyping(event.target) && selectedCase && !deleting) {
			event.preventDefault();
			void askDelete(selectedCase.username);
		}
	}
</script>

<svelte:window onkeydown={onKeydown} />

<DeleteDialog record={deleting} busy={deleteBusy} onKeep={() => (deleting = null)} onDelete={() => void confirmDelete()} />
<AddToPersonDialog username={linking} onClose={() => (linking = null)} onChanged={() => void load()} />

<section class="library">
	<header class="page-h">
		<h1 class="screen-title">Library</h1>
		<div class="tools">
			<label class="search">
				<Icon name="search" />
				<span class="visually-hidden">Filter usernames</span>
				<input
					type="search"
					placeholder="Filter usernames"
					bind:value={filter}
					data-filter
					autocomplete="off"
					spellcheck="false"
				/>
				<span class="kbd"><KeyHint keys={['Mod', 'F']} /></span>
			</label>
			<label class="visually-hidden" for="lib-sort">Sort by</label>
			<select id="lib-sort" bind:value={librarySession.sort}>
				{#each CASE_SORTS as sort (sort.id)}
					<option value={sort.id}>{sort.label}</option>
				{/each}
			</select>
			<button type="button" class="primary" onclick={() => void goto(to('/scan'))}><Icon name="radar" />New scan</button>
		</div>
	</header>

	{#if app.status?.legacy_data_found && !librarySession.legacyDismissed && loaded && !loadError}
		<Callout
			tone="info"
			title="Found your existing data"
			text="A database from the earlier version is already on this PC: {plural(overview.usernames, 'username')}, {plural(
				overview.found,
				'account'
			)} found. It is used as it is. Nothing was copied or changed."
		>
			<span class="path">{dbPath}</span>
			{#snippet action()}
				<button type="button" onclick={() => (librarySession.legacyDismissed = true)}>Got it</button>
			{/snippet}
		</Callout>
	{/if}

	{#if loadError}
		<Callout
			tone="danger"
			alert
			title="The library could not be loaded"
			text="The database could not be opened. Your data has not been changed. Check that no other program is holding the file, then try again."
		>
			{#if dbPath}<span class="path">{dbPath}</span>{/if}
			{#if loadError.detail}<details><summary>Details</summary><p class="path">{loadError.message} {loadError.detail}</p></details>{/if}
			{#snippet action()}
				<button type="button" onclick={() => void load()}><Icon name="refresh-cw" />Retry</button>
				<button type="button" class="ghost" onclick={reveal}><Icon name="folder" />Show in folder</button>
			{/snippet}
		</Callout>
	{:else if !loaded}
		<div class="loading">
			<Skeleton rows={8} label="Loading your library" />
			<p class="meta">Reading your database…</p>
		</div>
	{:else if cases.length === 0}
		<div class="empty-card">
			<EmptyState
				icon="search"
				text="Nothing scanned yet"
				note="Scan a username and it is saved here, with every site that was checked."
			>
				{#snippet action()}
					<form class="start" onsubmit={startScan}>
						<label class="visually-hidden" for="lib-start">Username to scan</label>
						<input id="lib-start" type="text" placeholder="Username to scan" bind:value={startName} autocomplete="off" spellcheck="false" />
						<button type="submit" class="primary"><Icon name="radar" />Start scan</button>
					</form>
				{/snippet}
			</EmptyState>
		</div>
	{:else}
		<LibraryOverview {overview}>
			{#snippet connections()}<ConnectionsEntry />{/snippet}
		</LibraryOverview>
		{#if shown.length === 0}
			<div class="empty-card">
				<EmptyState
					icon="search"
					text="No username matches “{filter.trim()}”"
					note="{plural(cases.length, 'username is', 'usernames are')} stored. Try a shorter piece of the name."
				>
					{#snippet action()}
						<button type="button" onclick={() => (filter = '')}><Icon name="x" />Clear filter</button>
					{/snippet}
				</EmptyState>
			</div>
		{:else}
			<div class="lib" class:with-preview={wide && selectedCase !== null}>
				<div class="list">
					<div class="table">
						<UsernameTable rows={shown} onOpen={open} onSelect={(row) => (selected = row.username)} selectFirst />
					</div>
					<p class="hint meta">
						<span><KeyHint keys={['Enter']} /> opens the record</span>
						<span><KeyHint keys={['↑', '↓']} /> move</span>
						<span><KeyHint keys={['Delete']} /> asks first</span>
					</p>
				</div>
				{#if wide && selectedCase}
					<CasePreview
						summary={selectedCase}
						record={preview}
						facts={previewFacts}
						onOpen={() => open(selectedCase)}
						onPerson={(name) => void goto(personHref(name))}
						onLink={() => (linking = selectedCase.username)}
						onDelete={() => void askDelete(selectedCase.username)}
					/>
				{/if}
			</div>
		{/if}
	{/if}
</section>

<style>
	.library {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		height: 100%;
		min-height: 0;
	}
	.page-h {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3);
	}
	.page-h h1 {
		margin: 0;
	}
	.tools {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
		margin-left: auto;
		min-width: 0;
	}
	.search {
		position: relative;
		display: flex;
		align-items: center;
		width: 16rem;
		max-width: 100%;
		color: var(--ink-3);
	}
	.search :global(svg) {
		position: absolute;
		left: var(--s-2);
		pointer-events: none;
	}
	.search input {
		width: 100%;
		padding-left: 1.9rem;
		padding-right: 4.5rem;
	}
	.search .kbd {
		position: absolute;
		right: var(--s-2);
		pointer-events: none;
	}
	.path {
		font-family: var(--font-mono);
		font-size: var(--t-meta);
		color: var(--ink-1);
		overflow-wrap: anywhere;
		margin: 0;
	}
	.loading {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.empty-card {
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: var(--raise-1);
		padding: var(--s-6) var(--s-4);
	}
	.start {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
		width: min(28rem, 100%);
	}
	.start input {
		flex: 1;
		min-width: 10rem;
	}
	.lib {
		flex: 1;
		min-height: 0;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--s-5);
		align-items: start;
	}
	.lib.with-preview {
		grid-template-columns: minmax(0, 1fr) 20rem;
	}
	/* The column track is pinned to the box: an implicit (auto) track grew to
	 * the table's 50rem minimum and slid the table under the preview. Now the
	 * table scrolls sideways inside its own viewport instead. */
	.list {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		grid-template-rows: minmax(0, 1fr) auto;
		min-width: 0;
		gap: var(--s-2);
		height: 100%;
		min-height: 0;
	}
	.table {
		min-height: 12rem;
		height: 100%;
	}
	.hint {
		display: flex;
		gap: var(--s-3);
		flex-wrap: wrap;
		align-items: center;
	}
	@media (max-width: 760px) {
		.tools {
			margin-left: 0;
			width: 100%;
		}
		.search {
			flex: 1;
			width: auto;
		}
	}
</style>
