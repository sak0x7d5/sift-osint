<!--
	The idle Scan form (TAURI_UI_DESIGN.md 7.3 and the owner-edited scan.html):
	the username prompt, the two switches (What you know… slides in only when
	analysis is on and a model exists), the "no model" caution, and the run
	settings box ("YOUR SETTINGS", one mono line, Change). Presentational:
	everything comes in as props, every action goes out as a callback.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { CaseSummary } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Switch from '#lib/components/ui/Switch.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import KvLine from '#lib/components/ui/KvLine.svelte';
	import UsernameCombobox from './UsernameCombobox.svelte';
	import type { SettingsItem } from './scan';

	type Props = {
		username: string;
		cases: readonly CaseSummary[] | null;
		analyse: boolean;
		diagnostics: boolean;
		hasModel: boolean;
		/** Why Scan is off (the site list failed to load), or null. */
		offReason: string | null;
		emptyError: boolean;
		settings: SettingsItem[] | null;
		onSubmit: () => void;
		onPick: (c: CaseSummary) => void;
		onLibrary: () => void;
		onSetUpModel: () => void;
		onChangeSettings: () => void;
		onDiagnostics: (on: boolean) => void;
		/** How many anchors this run carries, and opening their dialog. */
		anchorCount?: number;
		onAnchors?: () => void;
		/** Under the settings box: the recorded-scan preview entry. */
		extra?: Snippet;
		input?: HTMLInputElement;
	};

	let {
		username = $bindable(),
		cases,
		analyse = $bindable(),
		diagnostics,
		hasModel,
		offReason,
		emptyError,
		settings,
		onSubmit,
		onPick,
		onLibrary,
		onSetUpModel,
		onChangeSettings,
		onDiagnostics,
		anchorCount = 0,
		onAnchors,
		extra,
		input = $bindable()
	}: Props = $props();

	const prefix = uniquePrefix('scanform');

	const anchorsShown = $derived(analyse && hasModel);
</script>

<form
	class="hero"
	aria-label="New scan"
	onsubmit={(event) => {
		event.preventDefault();
		onSubmit();
	}}
>
	<UsernameCombobox
		bind:value={username}
		bind:input
		{cases}
		disabled={offReason !== null}
		invalid={emptyError}
		describedBy={emptyError ? { prefix, n: 0 } : offReason !== null ? { prefix, n: 1 } : undefined}
		{onPick}
		{onLibrary}
	/>
	{#if emptyError}
		<p id={domId(prefix, 0)} class="field-error" role="alert"><Icon name="octagon-alert" />Type a username first.</p>
	{/if}
	{#if offReason !== null}
		<p id={domId(prefix, 1)} class="reason">{offReason}</p>
	{/if}

	<div class="opts">
		<Switch bind:checked={analyse} label="Analyse with AI" />
		{#if analyse && !hasModel}
			<Tag variant="caution" text="not set up" />
			<button type="button" class="link" onclick={onSetUpModel}>Set up</button>
		{/if}
		<span class="reveal" class:show={anchorsShown} id={domId(prefix, 2)} aria-hidden={anchorsShown ? undefined : 'true'}>
			<button type="button" class="sm" disabled={!onAnchors} tabindex={anchorsShown ? 0 : -1} onclick={() => onAnchors?.()}
				><Icon name="link" />What you know…{#if anchorCount > 0}{' '}<span class="count">{anchorCount}</span>{/if}</button
			>
			<span class="hint">{anchorCount > 0 ? 'for this run only' : 'optional: separates people who share this name'}</span>
		</span>
		<span class="diag">
			<Switch checked={diagnostics} label="Show diagnostics" onChange={onDiagnostics} />
		</span>
	</div>
	<p class="meta">Analysis is off every time the app starts. It is a choice for each run.</p>
</form>

{#if analyse && !hasModel}
	<div class="narrow">
		<Callout
			tone="caution"
			title="No model configured"
			text="Analysis needs an AI model, on this PC or at a cloud provider. The scan can still run without it, and your found accounts are saved either way."
		>
			{#snippet action()}
				<button type="button" class="sm" onclick={onSetUpModel}><Icon name="settings" />Open Settings</button>
			{/snippet}
		</Callout>
	</div>
{/if}

<section class="uses" aria-labelledby={domId(prefix, 3)}>
	<h2 id={domId(prefix, 3)} class="uses-h"><span>Your</span> <span class="glow">Settings</span></h2>
	<div class="uses-line">
		{#if settings}
			<KvLine items={settings} label="Settings this scan will use" />
		{:else}
			<span class="meta">Your settings could not be read. Settings says why.</span>
		{/if}
		<button type="button" class="sm change" onclick={onChangeSettings}><Icon name="settings" />Change</button>
	</div>
</section>
{#if extra}{@render extra()}{/if}

<style>
	.hero {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		max-width: 48rem;
		min-width: 0;
	}
	.field-error {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		margin: 0;
		color: var(--danger);
	}
	.reason,
	.meta {
		margin: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.opts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2) var(--s-5);
	}
	.diag {
		margin-left: auto;
	}
	.reveal {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		max-width: 0;
		overflow: hidden;
		opacity: 0;
		visibility: hidden;
		transform: translateX(-8px);
		white-space: nowrap;
		transition:
			max-width var(--m-base) var(--ease),
			opacity var(--m-base) var(--ease),
			transform var(--m-base) var(--ease),
			visibility 0s linear var(--m-base);
	}
	.reveal.show {
		max-width: 32rem;
		overflow: visible;
		opacity: 1;
		visibility: visible;
		transform: none;
		transition-delay: 0s;
	}
	.count {
		font: 500 var(--t-label) / 1 var(--font-mono);
		color: var(--primary);
	}
	.hint {
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
	.narrow {
		max-width: 48rem;
	}
	.uses {
		position: relative;
		max-width: 48rem;
		margin-top: var(--s-3);
		padding: 1rem var(--s-4) 0.75rem;
		border: 1px solid color-mix(in srgb, var(--primary) 45%, var(--line));
		border-radius: var(--r-2);
	}
	.uses-h {
		position: absolute;
		top: 0;
		left: var(--s-3);
		transform: translateY(-50%);
		margin: 0;
		padding: 0 0.5rem;
		background: var(--bg);
		font: 500 0.6875rem / 1 var(--font-mono);
		letter-spacing: 0.16em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.glow {
		color: var(--primary);
		text-shadow:
			0 0 10px color-mix(in srgb, var(--primary) 70%, transparent),
			0 0 2px color-mix(in srgb, var(--primary) 60%, transparent);
	}
	.uses-line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.5rem var(--s-4);
	}
	.change {
		margin-left: auto;
		color: var(--primary);
		background: transparent;
		border-color: color-mix(in srgb, var(--primary) 45%, var(--line));
	}
	.change:hover:not(:disabled) {
		background: var(--tint-accent);
	}
	@media (max-width: 760px) {
		.hint {
			display: none;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.reveal {
			transition: none;
		}
	}
</style>
