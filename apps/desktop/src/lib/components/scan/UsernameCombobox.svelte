<!--
	The username prompt (TAURI_UI_DESIGN.md 7.3): a 48px console field with the
	Scan button inside its right edge, and a combobox of recent usernames.
	Focus or ↓ opens the last five (identicon, name, found · hit rate · age);
	typing filters them; ↑/↓ + Enter picks one (a stored name asks to resume,
	which the caller decides); a name with no match is offered as a new scan.
	Usernames are user data: interpolation only.
-->
<script lang="ts">
	import type { CaseSummary } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '#lib/components/ui/Identicon.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import { caseMeta, recentOptions, storedCase } from './scan';

	type Props = {
		value: string;
		cases: readonly CaseSummary[] | null;
		disabled?: boolean;
		invalid?: boolean;
		/** The element describing an error or a reason, if any, as the
		 * domId(prefix, n) parts its owner built it from. */
		describedBy?: { prefix: string; n: number };
		onPick: (c: CaseSummary) => void;
		onLibrary: () => void;
		input?: HTMLInputElement;
	};

	let {
		value = $bindable(),
		cases,
		disabled = false,
		invalid = false,
		describedBy,
		onPick,
		onLibrary,
		input = $bindable()
	}: Props = $props();

	const prefix = uniquePrefix('combo');

	let open = $state(false);
	let sel = $state(-1);
	const now = new Date();

	const options = $derived(cases ? recentOptions(cases, value) : []);
	const typed = $derived(value.trim());
	const isNew = $derived(typed !== '' && cases !== null && storedCase(cases, typed) === null);

	function show() {
		if (disabled) return;
		open = true;
	}
	function hide() {
		open = false;
		sel = -1;
	}

	function pick(c: CaseSummary) {
		value = c.username;
		hide();
		onPick(c);
	}

	function onKeydown(event: KeyboardEvent) {
		if (event.key === 'ArrowDown') {
			event.preventDefault();
			show();
			sel = Math.min(sel + 1, options.length - 1);
		} else if (event.key === 'ArrowUp') {
			event.preventDefault();
			sel = Math.max(sel - 1, -1);
		} else if (event.key === 'Enter') {
			const c = open && sel >= 0 ? options[sel] : undefined;
			if (c) {
				event.preventDefault();
				pick(c);
			} else {
				hide(); // the form submits the typed name
			}
		} else if (event.key === 'Escape' && open) {
			event.preventDefault();
			event.stopPropagation();
			hide();
		}
	}
</script>

<div class="combo">
	<label class="label" for={domId(prefix, 1)}>Username</label>
	<div class="prompt" class:bad={invalid} class:off={disabled}>
		<span class="gt" aria-hidden="true">&gt;</span>
		<input
			id={domId(prefix, 1)}
			bind:this={input}
			bind:value
			type="text"
			class="input"
			role="combobox"
			aria-expanded={open}
			aria-controls={domId(prefix, 0)}
			aria-autocomplete="list"
			aria-activedescendant={open && sel >= 0 ? domId(prefix, 2, sel) : undefined}
			aria-invalid={invalid ? 'true' : undefined}
			aria-describedby={describedBy ? domId(describedBy.prefix, describedBy.n) : undefined}
			placeholder="type a username, or ↓ for recent"
			autocomplete="off"
			spellcheck="false"
			{disabled}
			onfocus={show}
			oninput={() => {
				sel = -1;
				show();
			}}
			onblur={hide}
			onkeydown={onKeydown}
		/>
		<button type="submit" class="primary go" {disabled}><Icon name="radar" />Scan</button>
	</div>

	<div class="pop" hidden={!open}>
		{#if cases === null || options.length > 0}<div class="pop-h label">Recent usernames</div>{/if}
		{#if cases === null}
			<Skeleton rows={2} label="Loading recent usernames" />
		{/if}
		<ul id={domId(prefix, 0)} role="listbox" aria-label="Recent usernames">
			{#each options as c, i (c.username)}
				{@const meta = caseMeta(c, now)}
				<li
					id={domId(prefix, 2, i)}
					role="option"
					aria-selected={i === sel}
					onmousedown={(event) => {
						event.preventDefault();
						pick(c);
					}}
				>
					<Identicon username={c.username} size="sm" />
					<span class="u wrap-anywhere">{c.username}</span>
					<span class="m"><span class="n" class:zero={meta.found === 0}>{meta.found}</span>{meta.rest}</span>
				</li>
			{/each}
		</ul>
		{#if cases !== null && options.length === 0 && typed === ''}
			<p class="none">No usernames scanned yet.</p>
		{/if}
		{#if isNew}
			<p class="new"><kbd>Enter</kbd> scans <span class="mono wrap-anywhere">{typed}</span>, a new username</p>
		{/if}
		<div class="pop-f">
			<kbd>↑</kbd><kbd>↓</kbd> choose · <kbd>Enter</kbd> scan · stored usernames ask to resume
			<button
				type="button"
				class="link"
				onmousedown={(event) => event.preventDefault()}
				onclick={() => {
					hide();
					onLibrary();
				}}>All in Library</button
			>
		</div>
	</div>
</div>

<style>
	.combo {
		position: relative;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
	}
	.prompt {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		height: 3rem;
		padding: 0 0.4rem 0 var(--s-4);
		background: var(--bg);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
		min-width: 0;
	}
	.prompt:focus-within {
		border-color: var(--primary);
		box-shadow: 0 0 0 1px var(--primary);
	}
	.prompt.bad {
		border-color: var(--danger);
		box-shadow: 0 0 0 1px var(--danger);
	}
	.prompt.off {
		background: var(--raise-1);
	}
	.gt {
		font: 600 1.25rem / 1 var(--font-mono);
		color: var(--primary);
		flex: none;
	}
	.prompt .input {
		flex: 1 1 auto;
		min-width: 0;
		height: 100%;
		min-height: 0;
		padding: 0;
		border: 0;
		background: transparent;
		font: 500 1.25rem / 1 var(--font-mono);
		letter-spacing: 0.02em;
		color: var(--ink-1);
		box-shadow: none;
	}
	.prompt .input:focus,
	.prompt .input:focus-visible {
		outline: none;
		box-shadow: none;
	}
	.prompt.off .input {
		color: var(--ink-3);
		cursor: not-allowed;
	}
	.go {
		flex: none;
		min-height: 2.25rem;
	}
	.pop {
		position: absolute;
		left: 0;
		right: 0;
		top: calc(100% + 6px);
		z-index: 25;
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		box-shadow: var(--shadow);
		padding: var(--s-2);
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.pop[hidden] {
		display: none;
	}
	.pop-h {
		padding: 0.3rem 0.5rem 0.4rem;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	li {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--s-3);
		padding: 0 0.5rem;
		min-height: 2.25rem;
		border-radius: var(--r-1);
		cursor: pointer;
	}
	li:hover,
	li[aria-selected='true'] {
		background: var(--tint-accent);
	}
	li[aria-selected='true'] {
		box-shadow: inset 2px 0 0 var(--primary);
	}
	.u {
		font: 500 0.9375rem / 1.2 var(--font-mono);
		color: var(--ink-1);
	}
	.m {
		font: 400 0.75rem / 1 var(--font-mono);
		color: var(--ink-2);
		white-space: nowrap;
	}
	.n {
		color: var(--st-found);
		font-weight: 500;
	}
	.n.zero {
		color: var(--ink-2);
	}
	.none,
	.new {
		margin: 0;
		padding: 0.5rem;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.new {
		border-top: 1px solid var(--line);
	}
	.pop-f {
		padding: 0.45rem 0.5rem 0.2rem;
		border-top: 1px solid var(--line);
		display: flex;
		gap: 0.35rem;
		align-items: center;
		flex-wrap: wrap;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.pop-f .link {
		margin-left: auto;
	}
	@media (max-width: 760px) {
		.prompt .input {
			font-size: 1rem;
		}
		.m {
			display: none;
		}
	}
</style>
