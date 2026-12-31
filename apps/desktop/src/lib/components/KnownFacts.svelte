<!--
  "What do you already know?": the facts every account is checked against
  (the engine calls them anchors). What is chosen, one row to add another, and
  facts the pages already gave, to pick from. The same piece before a first
  build, in the Rebuild dialog and in the scan's own dialog.

  `commit()` takes in a value typed but not added yet, so that pressing Build
  never silently drops it; false when it could not be used.
  Values are user or page text: shown as text only.
-->
<script lang="ts">
	import type { AnchorInput } from '#lib/api/types.ts';
	import { KNOWN_KINDS, addAnchor, autoField, knownLabel, type Suggestion } from '#lib/ai/anchors.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import Icon from '#lib/icons/Icon.svelte';

	type Props = {
		facts: readonly AnchorInput[];
		onChange: (facts: AnchorInput[]) => void;
		suggestions?: readonly Suggestion[];
		/** Something is typed but not added yet. */
		typed?: boolean;
	};
	let { facts, onChange, suggestions = [], typed = $bindable(false) }: Props = $props();

	const p = uniquePrefix('known');
	let kind = $state('full_name');
	let value = $state('');
	let problem = $state<string | null>(null);
	let box: HTMLInputElement | undefined = $state();
	const example = $derived(KNOWN_KINDS.find((k) => k.field === kind)?.example ?? '');

	$effect(() => {
		typed = value.trim() !== '';
	});

	function add(field: string, text: string): AnchorInput[] | null {
		const result = addAnchor(facts, field, text);
		if ('error' in result) {
			problem = result.error;
			return null;
		}
		problem = null;
		onChange(result.anchors);
		return result.anchors;
	}

	function submit() {
		// An email or a web address says what it is, whatever the list shows.
		if (add(autoField(value) ?? kind, value)) value = '';
		box?.focus();
	}

	/** The facts with anything still in the box, or null when it is no good. */
	export function commit(): AnchorInput[] | null {
		if (value.trim() === '') return [...facts];
		const next = add(autoField(value) ?? kind, value);
		if (next) value = '';
		else box?.focus();
		return next;
	}
</script>

<div class="known">
	{#if facts.length > 0}
		<ul class="chosen" aria-label="What you know">
			{#each facts as fact, i (i)}
				<li>
					<span class="kind">{knownLabel(fact.field)}</span>
					<span class="wrap-anywhere">{fact.value}</span>
					<button
						type="button"
						class="ghost sm"
						aria-label="Remove {knownLabel(fact.field)}: {fact.value}"
						onclick={() => onChange(facts.filter((_, j) => j !== i))}><Icon name="x" /></button
					>
				</li>
			{/each}
		</ul>
	{/if}

	<form
		class="add"
		onsubmit={(event) => {
			event.preventDefault();
			submit();
		}}
	>
		<label class="visually-hidden" for={domId(p, 0)}>Kind of fact</label>
		<select id={domId(p, 0)} bind:value={kind}>
			{#each KNOWN_KINDS as option (option.field)}<option value={option.field}>{option.label}</option>{/each}
		</select>
		<label class="visually-hidden" for={domId(p, 1)}>Value</label>
		<input
			id={domId(p, 1)}
			class="value"
			type="text"
			bind:this={box}
			bind:value
			placeholder={example}
			autocomplete="off"
			spellcheck="false"
			aria-invalid={problem !== null}
			aria-describedby={problem ? domId(p, 2) : undefined}
		/>
		<button type="submit" disabled={value.trim() === ''}>Add</button>
	</form>
	{#if problem}<p class="problem" id={domId(p, 2)} role="alert">{problem}</p>{/if}

	{#if suggestions.length > 0}
		<div class="seen">
			<p class="meta">Or pick from the pages. Only what you know is true: a wrong one leads to the wrong person.</p>
			<ul>
				{#each suggestions as fact, i (i)}
					<li>
						<button type="button" class="ghost" onclick={() => add(fact.field, fact.value)}>
							<Icon name="plus" />
							<span class="kind">{knownLabel(fact.field)}</span>
							<span class="wrap-anywhere">{fact.value}</span>
							<span class="meta sites">{plural(fact.sites, 'site')}</span>
						</button>
					</li>
				{/each}
			</ul>
		</div>
	{/if}
</div>

<style>
	.known {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		min-width: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.chosen {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
	}
	.chosen li {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
		padding: 0 0 0 var(--s-3);
		border: 1px solid var(--primary);
		border-radius: var(--r-1);
		background: var(--tint-accent);
		color: var(--ink-1);
	}
	.kind {
		flex: none;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.add {
		display: grid;
		grid-template-columns: 10rem minmax(0, 1fr) auto;
		gap: var(--s-2);
	}
	.problem,
	.meta {
		margin: 0;
		font-size: var(--t-meta);
	}
	.problem {
		color: var(--danger);
	}
	.meta {
		color: var(--ink-2);
	}
	.seen {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	.seen button {
		display: grid;
		grid-template-columns: auto 6.5rem minmax(0, 1fr) auto;
		width: 100%;
		gap: var(--s-2);
		align-items: center;
		padding: 0 var(--s-2);
		text-align: left;
		white-space: normal;
		font-weight: 400;
		color: var(--ink-1);
	}
	.seen button :global(.icon) {
		color: var(--primary);
	}
	@media (max-width: 760px) {
		.add {
			grid-template-columns: minmax(0, 1fr) auto;
		}
		.add select {
			grid-column: 1 / -1;
		}
	}
</style>
