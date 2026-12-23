<!--
  From one username: which person is it? One click on an existing person adds
  it; or give a new person a name. Only for a username that is in no person
  yet (one username belongs to one person).
-->
<script lang="ts">
	import Dialog from '../Dialog.svelte';
	import PersonMark from './PersonMark.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import { createPerson, listPeople, toAppError } from '#lib/api/client.ts';
	import type { PersonSummary } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { MAX_PERSON_NAME } from '#lib/people.ts';
	import { toasts } from '../toasts.svelte.ts';
	import { addToPerson } from './actions.ts';

	type Props = {
		/** null = closed. */
		username: string | null;
		onClose: () => void;
		/** After every change, an Undo included. */
		onChanged: () => void;
	};
	let { username, onClose, onChanged }: Props = $props();

	const p = uniquePrefix('add-to');
	let people: PersonSummary[] | null = $state.raw(null);
	let name = $state('');
	let problem: string | null = $state(null);
	let busy = $state(false);

	$effect(() => {
		if (username === null) return;
		name = '';
		problem = null;
		busy = false;
		people = null;
		listPeople()
			.then((list) => (people = list))
			.catch((error) => {
				people = [];
				problem = toAppError(error).message;
			});
	});

	async function add(person: string) {
		if (username === null || busy) return;
		busy = true;
		const added = await addToPerson(person, username, onChanged);
		busy = false;
		if (added) onClose();
	}

	async function create() {
		if (username === null || busy || name.trim() === '') return;
		busy = true;
		problem = null;
		try {
			const stored = await createPerson(name, [username]);
			toasts.show('success', `Created ${stored} with ${username}.`);
			onChanged();
			onClose();
		} catch (error) {
			problem = toAppError(error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog open={username !== null} title={`Who is ${username ?? ''}?`} {onClose}>
	{#if people === null}
		<p class="quiet">Reading your people…</p>
	{:else if people.length > 0}
		<ul>
			{#each people as person (person.name)}
				<li>
					<button type="button" class="pick" disabled={busy} onclick={() => void add(person.name)}>
						<PersonMark usernames={person.usernames} />
						<span class="who">
							<strong class="wrap-anywhere">{person.name}</strong>
							<span class="quiet names">{person.usernames.join(', ') || 'no usernames yet'}</span>
						</span>
						<Icon name="chevron-right" />
					</button>
				</li>
			{/each}
		</ul>
	{/if}
	<form
		onsubmit={(event) => {
			event.preventDefault();
			void create();
		}}
	>
		<label for={domId(p, 0)}>{people !== null && people.length > 0 ? 'Or a new person' : 'Name this person'}</label>
		<div class="new">
			<input
				id={domId(p, 0)}
				type="text"
				bind:value={name}
				maxlength={MAX_PERSON_NAME}
				placeholder="Name"
				autocomplete="off"
				spellcheck="false"
				aria-invalid={problem !== null}
				aria-describedby={problem !== null ? domId(p, 1) : undefined}
			/>
			<button type="submit" class="primary" disabled={busy || name.trim() === ''}>Create</button>
		</div>
		{#if problem !== null}<p class="problem" id={domId(p, 1)} role="alert">{problem}</p>{/if}
	</form>
	{#snippet actions()}
		<button type="button" onclick={onClose}>Cancel</button>
	{/snippet}
</Dialog>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		max-height: 18rem;
		overflow: auto;
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	li + li {
		border-top: 1px solid var(--line);
	}
	.pick {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		justify-content: stretch;
		gap: var(--s-3);
		width: 100%;
		min-height: 0;
		padding: var(--s-2) var(--s-3);
		background: none;
		border: 0;
		border-radius: 0;
		text-align: left;
		white-space: normal;
	}
	.pick:hover:not(:disabled) {
		background: var(--raise-2);
	}
	.pick:focus-visible {
		outline-offset: -2px;
	}
	.who {
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
		min-width: 0;
		line-height: 1.3;
	}
	.names {
		font-family: var(--font-mono);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	form {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	ul + form {
		margin-top: var(--s-2);
	}
	form label {
		font-weight: 500;
	}
	.new {
		display: flex;
		gap: var(--s-2);
	}
	.new input {
		flex: 1;
	}
	.quiet {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
		font-weight: 400;
	}
	.problem {
		margin: 0;
		color: var(--danger);
		font-size: var(--t-meta);
	}
</style>
