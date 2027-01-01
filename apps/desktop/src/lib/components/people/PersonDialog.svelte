<!--
  Make a person, or add usernames to one: a name (new people only) and the
  stored usernames to tick. A username that is in another person is listed
  with that person's name and cannot be ticked, because one username belongs
  to one person. The engine's refusals (a name that is taken, a username that
  was linked meanwhile) show here and the dialog stays open.
-->
<script lang="ts">
	import Dialog from '../Dialog.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import { createPerson, linkUsernames, listCases, toAppError } from '#lib/api/client.ts';
	import type { CaseSummary } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import { MAX_PERSON_NAME, usernameChoices } from '#lib/people.ts';

	type Props = {
		open: boolean;
		/** Set: add usernames to this person. Not set: a new person. */
		person?: string;
		/** Ticked when the dialog opens. */
		picked?: readonly string[];
		onClose: () => void;
		/** With the person's name as stored. */
		onDone: (name: string) => void;
	};
	let { open, person, picked = [], onClose, onDone }: Props = $props();

	const p = uniquePrefix('person');
	let name = $state('');
	let query = $state('');
	let cases: CaseSummary[] | null = $state.raw(null);
	let ticked: ReadonlySet<string> = $state.raw(new Set());
	let problem: string | null = $state(null);
	let busy = $state(false);

	$effect(() => {
		if (!open) return;
		name = '';
		query = '';
		problem = null;
		busy = false;
		cases = null;
		ticked = new Set(picked);
		listCases()
			.then((list) => (cases = list))
			.catch((error) => {
				cases = [];
				problem = toAppError(error).message;
			});
	});

	const choices = $derived(usernameChoices(cases ?? [], query).filter((choice) => person === undefined || choice.person !== person));
	const ready = $derived(!busy && (person === undefined ? name.trim() !== '' : ticked.size > 0));

	function toggle(username: string) {
		const next = new Set(ticked);
		if (!next.delete(username)) next.add(username);
		ticked = next;
	}

	async function save() {
		if (!ready) return;
		busy = true;
		problem = null;
		try {
			const usernames = [...ticked];
			if (person === undefined) onDone(await createPerson(name, usernames));
			else {
				await linkUsernames(person, usernames);
				onDone(person);
			}
		} catch (error) {
			problem = toAppError(error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog {open} title={person === undefined ? 'New person' : `Add usernames to ${person}`} {onClose} wide initialFocus="input">
	<form
		id={domId(p, 9)}
		onsubmit={(event) => {
			event.preventDefault();
			void save();
		}}
	>
		{#if person === undefined}
			<label class="field">
				<span>Name</span>
				<input
					type="text"
					bind:value={name}
					maxlength={MAX_PERSON_NAME}
					placeholder="A name you will recognise"
					autocomplete="off"
					spellcheck="false"
					aria-describedby={domId(p, 1)}
					aria-invalid={problem !== null}
				/>
			</label>
		{/if}
		<fieldset>
			<legend>Usernames{#if ticked.size > 0}<span class="count">{ticked.size}</span>{/if}</legend>
			<input type="search" bind:value={query} placeholder="Filter usernames" aria-label="Filter usernames" autocomplete="off" spellcheck="false" />
			<ul>
				{#if cases === null}
					<li class="quiet">Reading usernames…</li>
				{:else}
					{#each choices as choice (choice.username)}
						<li>
							<label class="row" class:off={choice.person !== null}>
								<input
									type="checkbox"
									checked={ticked.has(choice.username)}
									disabled={choice.person !== null}
									onchange={() => toggle(choice.username)}
								/>
								<Identicon username={choice.username} size="sm" />
								<span class="mono wrap-anywhere">{choice.username}</span>
								<span class="quiet wrap-anywhere"
									>{choice.person !== null ? `in ${choice.person}` : plural(choice.found, 'account')}</span
								>
							</label>
						</li>
					{:else}
						<li class="quiet">{query.trim() === '' ? 'No other username is stored. Scan one first.' : 'No username matches.'}</li>
					{/each}
				{/if}
			</ul>
		</fieldset>
	</form>
	<p class="msg" class:problem={problem !== null} id={domId(p, 1)} role={problem ? 'alert' : undefined}>
		{problem ?? 'Each username keeps its own scans and record. You can take one out again at any time.'}
	</p>
	{#snippet actions()}
		<button type="button" onclick={onClose}>Cancel</button>
		<button type="button" class="primary" disabled={!ready} onclick={() => void save()}
			>{person === undefined ? 'Create person' : 'Add'}</button
		>
	{/snippet}
</Dialog>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	.field span,
	legend {
		padding: 0;
		color: var(--ink-1);
		font-weight: 500;
	}
	fieldset {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		margin: 0;
		padding: 0;
		border: 0;
		min-width: 0;
	}
	legend {
		margin-bottom: var(--s-1);
	}
	.count {
		margin-left: var(--s-2);
		font: 500 var(--t-label) / 1 var(--font-mono);
		color: var(--primary);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: var(--s-1);
		height: 15rem;
		overflow: auto;
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	li.quiet {
		padding: var(--s-2);
	}
	.row {
		display: grid;
		grid-template-columns: auto auto minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--s-3);
		padding: 0.35rem var(--s-2);
		border-radius: var(--r-1);
		cursor: pointer;
	}
	.row:hover {
		background: var(--raise-2);
	}
	.row.off {
		cursor: not-allowed;
		color: var(--ink-2);
	}
	.row input {
		margin: 0;
		accent-color: var(--primary);
	}
	.mono {
		font-family: var(--font-mono);
		font-weight: 500;
	}
	.quiet,
	.msg {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.msg {
		margin: 0;
	}
	.msg.problem {
		color: var(--danger);
	}
</style>
