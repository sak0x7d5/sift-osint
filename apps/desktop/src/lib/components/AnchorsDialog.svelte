<!--
	Anchors (TAURI_UI_DESIGN.md 7.10, plan 3.3): facts already known about the
	person, which separate people who share a username. A field / value table
	with Add, Remove selected and Done. The field is free text with the
	canonical profile fields as suggestions; an email or URL typed with no
	field is typed automatically; duplicates are compared canonically; no
	trust picker. Works on a copy: Done hands the list back, Esc / Cancel
	leaves the caller's list as it was. Values are user text, shown as text.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import type { AnchorInput } from '#lib/api/types.ts';
	import { CANONICAL_FIELDS, addAnchor } from '#lib/ai/anchors.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		open: boolean;
		anchors: readonly AnchorInput[];
		/** What the list is for, under the title ("this scan", "this profile"). */
		scope: string;
		onDone: (anchors: AnchorInput[]) => void;
		onCancel: () => void;
	};
	let { open, anchors, scope, onDone, onCancel }: Props = $props();

	const p = uniquePrefix('anchors');
	let rows = $state<AnchorInput[]>([]);
	let picked = $state<boolean[]>([]);
	let field = $state('');
	let value = $state('');
	let problem = $state<string | null>(null);

	// A fresh copy each time the dialog opens.
	$effect(() => {
		if (!open) return;
		rows = anchors.map((a) => ({ ...a }));
		picked = anchors.map(() => false);
		field = '';
		value = '';
		problem = null;
	});

	function add() {
		const result = addAnchor(rows, field, value);
		if ('error' in result) {
			problem = result.error;
			return;
		}
		rows = result.anchors;
		picked = [...picked, false];
		field = '';
		value = '';
		problem = null;
	}

	function removeSelected() {
		rows = rows.filter((_, i) => !picked[i]);
		picked = rows.map(() => false);
	}

	const anyPicked = $derived(picked.some(Boolean));
</script>

<Dialog {open} title="Anchors" onClose={onCancel} wide initialFocus="input">
	<p class="meta">For {scope}. Each anchor is a fact you already know about the person; sites that contradict it are kept apart.</p>
	{#if rows.length === 0}
		<p class="empty">No anchors yet.</p>
	{:else}
		<table class="anchors">
			<thead>
				<tr><th scope="col"><span class="visually-hidden">Select</span></th><th scope="col">Field</th><th scope="col">Value</th></tr>
			</thead>
			<tbody>
				{#each rows as row, i (i)}
					<tr>
						<td>
							<input
								type="checkbox"
								checked={picked[i] ?? false}
								onchange={(e) => (picked = picked.map((v, j) => (j === i ? e.currentTarget.checked : v)))}
								aria-label={`Select ${row.field} ${row.value}`}
							/>
						</td>
						<td class="mono">{row.field}</td>
						<td class="wrap-anywhere">{row.value}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}

	<form
		class="add"
		onsubmit={(event) => {
			event.preventDefault();
			add();
		}}
	>
		<label for={domId(p, 0)}>Field</label>
		<input id={domId(p, 0)} list={domId(p, 1)} bind:value={field} autocomplete="off" spellcheck="false" placeholder="e.g. location" />
		<datalist id={domId(p, 1)}>
			{#each CANONICAL_FIELDS as name (name)}<option value={name}></option>{/each}
		</datalist>
		<label for={domId(p, 2)}>Value</label>
		<input
			id={domId(p, 2)}
			bind:value
			autocomplete="off"
			spellcheck="false"
			aria-invalid={problem !== null}
			aria-describedby={domId(p, 3)}
		/>
		<button type="submit">Add</button>
	</form>
	<p class="meta" id={domId(p, 3)} class:problem={problem !== null} role={problem ? 'alert' : undefined}>
		{problem ?? 'Leave Field empty for an email address or a web address: it is filled in for you.'}
	</p>

	{#snippet actions()}
		<button type="button" disabled={!anyPicked} onclick={removeSelected}>Remove selected</button>
		<button type="button" onclick={onCancel}>Cancel</button>
		<button type="button" class="primary" onclick={() => onDone(rows.map((a) => ({ ...a })))}>Done</button>
	{/snippet}
</Dialog>

<style>
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.meta.problem {
		color: var(--danger);
	}
	.empty {
		margin: 0;
		color: var(--ink-3);
	}
	.anchors {
		width: 100%;
		border-collapse: collapse;
	}
	.anchors th {
		text-align: left;
		font: 500 var(--t-label) / 1.4 var(--font-mono);
		text-transform: uppercase;
		letter-spacing: 0.08em;
		color: var(--ink-2);
		padding: var(--s-1) var(--s-2);
		border-bottom: 1px solid var(--line);
	}
	.anchors td {
		padding: var(--s-1) var(--s-2);
		border-bottom: 1px solid var(--line);
		vertical-align: top;
	}
	.mono {
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
	}
	.add {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr) max-content minmax(0, 2fr) auto;
		gap: var(--s-2);
		align-items: center;
	}
	.add label {
		color: var(--ink-2);
	}
	@media (max-width: 760px) {
		.add {
			grid-template-columns: max-content minmax(0, 1fr);
		}
	}
</style>
