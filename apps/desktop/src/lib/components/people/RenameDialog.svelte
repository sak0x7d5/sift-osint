<!-- Rename a person. The engine's refusal (the name is taken) shows here. -->
<script lang="ts">
	import Dialog from '../Dialog.svelte';
	import { renamePerson, toAppError } from '#lib/api/client.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { MAX_PERSON_NAME } from '#lib/people.ts';

	type Props = { open: boolean; name: string; onClose: () => void; onDone: (name: string) => void };
	let { open, name, onClose, onDone }: Props = $props();

	const p = uniquePrefix('rename');
	let next = $state('');
	let problem: string | null = $state(null);
	let busy = $state(false);

	$effect(() => {
		if (!open) return;
		next = name;
		problem = null;
		busy = false;
	});

	async function save() {
		if (busy || next.trim() === '') return;
		busy = true;
		try {
			onDone(await renamePerson(name, next));
		} catch (error) {
			problem = toAppError(error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog {open} title={`Rename ${name}`} {onClose} initialFocus="input">
	<form
		onsubmit={(event) => {
			event.preventDefault();
			void save();
		}}
	>
		<label for={domId(p, 0)}>Name</label>
		<input
			id={domId(p, 0)}
			type="text"
			bind:value={next}
			maxlength={MAX_PERSON_NAME}
			autocomplete="off"
			spellcheck="false"
			aria-invalid={problem !== null}
			aria-describedby={problem !== null ? domId(p, 1) : undefined}
		/>
		{#if problem !== null}<p id={domId(p, 1)} role="alert">{problem}</p>{/if}
	</form>
	{#snippet actions()}
		<button type="button" onclick={onClose}>Cancel</button>
		<button type="button" class="primary" disabled={busy || next.trim() === ''} onclick={() => void save()}>Rename</button>
	{/snippet}
</Dialog>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	label {
		font-weight: 500;
	}
	p {
		margin: 0;
		color: var(--danger);
		font-size: var(--t-meta);
	}
</style>
