<!--
  People: persons known under several usernames, and pairs of usernames whose
  stored pages point at each other. Linking is always the user's own click.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { personHref, to } from '#lib/route.ts';
	import { listCases, listPeople, suggestLinks, toAppError } from '#lib/api/client.ts';
	import type { AppError, LinkSuggestion, PersonSummary } from '#lib/api/types.ts';
	import PeopleTable from '#lib/components/people/PeopleTable.svelte';
	import PersonDialog from '#lib/components/people/PersonDialog.svelte';
	import Suggestions from '#lib/components/people/Suggestions.svelte';
	import { addToPerson } from '#lib/components/people/actions.ts';
	import { hideSuggestion, peopleSession } from '#lib/components/people/session.svelte.ts';
	import Callout from '#lib/components/ui/Callout.svelte';
	import EmptyState from '#lib/components/ui/EmptyState.svelte';
	import KeyHint from '#lib/components/ui/KeyHint.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { groupSuggestions, shownPeople, type Suggestion } from '#lib/people.ts';

	let people: PersonSummary[] = $state.raw([]);
	let pairs: LinkSuggestion[] = $state.raw([]);
	let stored = $state(0);
	let loaded = $state(false);
	let loadError: AppError | null = $state(null);
	let filter = $state('');
	/** The dialog's ticked usernames; null = closed. */
	let creating: string[] | null = $state.raw(null);
	let adding: string | null = $state(null);

	const shown = $derived(shownPeople(people, filter));
	const suggestions = $derived(groupSuggestions(pairs, peopleSession.hidden));

	async function load() {
		try {
			[people, stored] = await Promise.all([listPeople(), listCases().then((cases) => cases.length)]);
			loadError = null;
		} catch (error) {
			loadError = toAppError(error);
		} finally {
			loaded = true;
		}
		// Reads every stored page, so the list does not wait for it; without
		// suggestions the screen is still complete.
		try {
			pairs = await suggestLinks();
		} catch {
			pairs = [];
		}
	}

	$effect(() => {
		void load();
	});

	async function add(suggestion: Suggestion & { kind: 'add' }) {
		adding = suggestion.key;
		await addToPerson(suggestion.person, suggestion.username, () => void load());
		adding = null;
	}

	function onKeydown(event: KeyboardEvent) {
		if (event.ctrlKey && !event.altKey && !event.metaKey && event.key.toLowerCase() === 'r') {
			event.preventDefault();
			void load().then(() => toasts.show('info', 'People reloaded.'));
		}
	}
</script>

<svelte:window onkeydown={onKeydown} />

<PersonDialog
	open={creating !== null}
	picked={creating ?? []}
	onClose={() => (creating = null)}
	onDone={(name) => {
		creating = null;
		void goto(personHref(name));
	}}
/>

<section class="people">
	<header class="page-h">
		<h1 class="screen-title">People</h1>
		<div class="tools">
			{#if people.length > 0}
				<label class="search">
					<Icon name="search" />
					<span class="visually-hidden">Filter people</span>
					<input type="search" placeholder="Name or username" bind:value={filter} data-filter autocomplete="off" spellcheck="false" />
					<span class="kbd"><KeyHint keys={['Mod', 'F']} /></span>
				</label>
			{/if}
			{#if stored > 0}
				<button type="button" class="primary" onclick={() => (creating = [])}><Icon name="users" />New person</button>
			{/if}
		</div>
	</header>

	{#if loadError}
		<Callout tone="danger" alert title="Your people could not be loaded" text={loadError.message}>
			{#if loadError.detail}<details><summary>Details</summary><p class="mono wrap-anywhere">{loadError.detail}</p></details>{/if}
			{#snippet action()}
				<button type="button" onclick={() => void load()}><Icon name="refresh-cw" />Retry</button>
			{/snippet}
		</Callout>
	{:else if !loaded}
		<Skeleton rows={6} label="Loading people" />
	{:else}
		{#if suggestions.length > 0}
			<Suggestions
				{suggestions}
				busy={adding}
				onCreate={(usernames) => (creating = usernames)}
				onAdd={(suggestion) => void add(suggestion)}
				onHide={hideSuggestion}
			/>
		{/if}
		{#if people.length === 0}
			<div class="empty-card">
				<EmptyState
					icon="users"
					text="Nobody here yet"
					note={stored === 0
						? 'Scan a username first. Then you can group usernames that belong to one person.'
						: 'One person often uses several usernames. Group them here to see all their accounts together and build one profile from all of them.'}
				>
					{#snippet action()}
						{#if stored === 0}
							<button type="button" class="primary" onclick={() => void goto(to('/scan'))}><Icon name="radar" />Scan a username</button>
						{:else}
							<button type="button" class="primary" onclick={() => (creating = [])}><Icon name="users" />New person</button>
						{/if}
					{/snippet}
				</EmptyState>
			</div>
		{:else if shown.length === 0}
			<div class="empty-card">
				<EmptyState icon="search" text="Nobody matches “{filter.trim()}”">
					{#snippet action()}
						<button type="button" onclick={() => (filter = '')}><Icon name="x" />Clear filter</button>
					{/snippet}
				</EmptyState>
			</div>
		{:else}
			<div class="table"><PeopleTable rows={shown} onOpen={(row) => void goto(personHref(row.name))} /></div>
		{/if}
	{/if}
</section>

<style>
	.people {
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
	.tools {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2);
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
	.table {
		flex: 1;
		min-height: 14rem;
	}
	.empty-card {
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: var(--raise-1);
		padding: var(--s-6) var(--s-4);
	}
	.mono {
		font-family: var(--font-mono);
	}
</style>
