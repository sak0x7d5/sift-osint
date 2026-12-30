<!--
	The rows a cloud provider needs, in the order a person has the answers:
	which company, the key from its website, then a model from the list that
	key opens. The key goes to the Windows credential store and is never shown
	again; the page knows only whether one is saved. The first model of the
	curated list (lib/ai/recommended.ts) that the provider really lists is
	badged and filled in when none is chosen. Model names are text only.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { dataSource, deleteApiKey, listCloudModels, openExternal, setApiKey, toAppError } from '#lib/api/client.ts';
	import type { AppError, CloudModelListing, CloudState } from '#lib/api/types.ts';
	import { CLOUD_PROVIDERS, cloudProvider, providerLabel } from '#lib/ai/providers.ts';
	import { recommendedModel } from '#lib/ai/recommended.ts';
	import { chargesCredit, hasFreeFilter, listErrorText } from '#lib/ai/model-picker.ts';
	import { domId } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import ToggleButton from '#lib/components/ui/ToggleButton.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import CloudModelCombobox from './CloudModelCombobox.svelte';
	import SettingsRow from './SettingsRow.svelte';

	type Props = {
		provider: string;
		address: string;
		addressOk: boolean;
		model: string;
		modelEdited: boolean;
		access: CloudState | null;
		keyMissing: boolean;
		disabled: boolean;
		onProvider: (id: string) => void;
		onModel: (id: string) => void;
		onKeyChange: () => Promise<void>;
		/** The server address as a row of its own, for a service sift does not know. */
		addressRow?: Snippet;
	};
	let { provider, address, addressOk, model, modelEdited, access, keyMissing, disabled, onProvider, onModel, onKeyChange, addressRow }: Props =
		$props();

	const native = dataSource('set_api_key') === 'engine';
	const preset = $derived(cloudProvider(provider));
	const name = $derived(providerLabel(provider));
	const needsKey = $derived(preset?.keyRequired ?? true);

	// ---- the key

	let keyInput = $state('');
	let busy = $state(false);

	function fail(error: unknown) {
		const e = toAppError(error);
		toasts.show('error', e.message, e.detail);
	}

	async function addKey() {
		if (keyInput.trim() === '' || busy) return;
		busy = true;
		try {
			await setApiKey(provider, keyInput);
			// The field is cleared at once: the key is never kept in the page.
			keyInput = '';
			await onKeyChange();
			toasts.show('success', 'API key saved in the Windows credential store');
		} catch (error) {
			fail(error);
		} finally {
			busy = false;
		}
	}

	async function removeKey() {
		busy = true;
		try {
			await deleteApiKey(provider);
			await onKeyChange();
		} catch (error) {
			fail(error);
		} finally {
			busy = false;
		}
	}

	async function openKeyPage() {
		if (!preset?.keyPage) return;
		try {
			await openExternal(preset.keyPage);
		} catch (error) {
			fail(error);
		}
	}

	// ---- the model list

	let listings = $state.raw<CloudModelListing[] | null>(null);
	let listError = $state<AppError | null>(null);
	let listLoading = $state(false);
	// OpenRouter only: show the free models unless the person asks for all.
	let freeOnly = $state(true);
	let listSeq = 0;

	const keyed = $derived(access !== null && (access.has_key || !needsKey));
	const recommended = $derived(recommendedModel(provider, listings));
	const paidOpenRouter = $derived(chargesCredit(provider, model, listings));

	async function loadModels(id: string, url: string, seq: number) {
		try {
			const list = await listCloudModels(id, url);
			if (seq !== listSeq) return;
			listings = list;
			listError = null;
			// Never assume a curated id exists: only one the provider listed.
			const pick = recommendedModel(id, list);
			if (model.trim() === '' && pick) onModel(pick);
		} catch (error) {
			if (seq !== listSeq) return;
			listings = null;
			listError = toAppError(error);
		} finally {
			if (seq === listSeq) listLoading = false;
		}
	}

	// Reloaded when the provider, the address or the saved key changes; the
	// address is typed, so a short pause first.
	$effect(() => {
		const id = provider;
		const url = address;
		const ready = addressOk && keyed;
		const seq = ++listSeq;
		listings = null;
		listError = null;
		listLoading = ready;
		if (!ready) return;
		const timer = setTimeout(() => {
			void loadModels(id, url, seq);
		}, 350);
		return () => clearTimeout(timer);
	});

	const listNote = $derived.by(() => {
		if (keyMissing) return 'Add your key first. The list of models then loads here.';
		if (listLoading) return 'Loading the list of models…';
		if (listError) return `${listErrorText(listError.code)} You can type the model's name instead.`;
		if (listings && listings.length === 0) return 'This service does not list its models. Type the name.';
		if (listings && freeOnly && hasFreeFilter(provider)) return `${plural(listings.filter((l) => l.free).length, 'free model')} to choose from.`;
		if (listings) return `${plural(listings.length, 'model')} to choose from.`;
		return 'Type the model’s name.';
	});
</script>

<SettingsRow label="Provider" help="The company whose AI reads the pages.">
	{#snippet control(row)}
		<select class="full" id={domId(row, 0)} value={provider} {disabled} onchange={(e) => onProvider(e.currentTarget.value)}>
			{#each CLOUD_PROVIDERS as option (option.id)}
				<option value={option.id}>{option.label}</option>
			{/each}
		</select>
	{/snippet}
</SettingsRow>

{#if addressRow}{@render addressRow()}{/if}

<SettingsRow
	label="API key"
	help={needsKey
		? `A private code that lets sift use your ${name} account, like a password. You create it on their website.`
		: 'A private code, like a password. Leave it out if your service does not ask for one.'}
	labelled={access?.has_key ? 'by' : 'for'}
>
	{#snippet control(row)}
		<div class="col">
			{#if access?.has_key}
				<div class="line">
					<span class="ok"><Icon name="check" />Key saved</span>
					<button type="button" disabled={disabled || busy} onclick={removeKey}>Remove key</button>
				</div>
			{:else}
				<div class="line">
					<input
						id={domId(row, 0)}
						type="password"
						autocomplete="off"
						spellcheck="false"
						placeholder="Paste your key"
						bind:value={keyInput}
						disabled={disabled || busy || !native}
						aria-describedby={domId(row, 3)}
						onkeydown={(e) => {
							if (e.key === 'Enter') void addKey();
						}}
					/>
					<button type="button" disabled={disabled || busy || !native || keyInput.trim() === ''} onclick={addKey}>Add key</button>
				</div>
				{#if preset?.keyPage}
					<button type="button" class="link key" onclick={openKeyPage}>Get a key from {name}<Icon name="arrow-up-right" /></button>
				{/if}
			{/if}
			<p class="note" id={domId(row, 3)}>
				{native || access?.has_key
					? 'Kept in the Windows credential store, not in your settings file.'
					: 'Adding a key needs the desktop app.'}
			</p>
		</div>
	{/snippet}
</SettingsRow>

<SettingsRow label="Model" help={`Which of their models reads the pages.${recommended ? ' The recommended one is a good start.' : ''}`} changed={modelEdited}>
	{#snippet control(row)}
		<div class="col">
			<CloudModelCombobox
				bind:value={() => model, onModel}
				{provider}
				{listings}
				{recommended}
				{freeOnly}
				inputId={{ prefix: row, n: 0 }}
				describedBy={{ prefix: row, n: 3 }}
				disabled={disabled || keyMissing}
			/>
			<div class="line between">
				<p class="note" class:err={listError !== null} id={domId(row, 3)}>{listNote}</p>
				{#if hasFreeFilter(provider) && listings && listings.length > 0}
					<ToggleButton size="sm" label="Free only" pressed={freeOnly} onToggle={() => (freeOnly = !freeOnly)} />
				{/if}
			</div>
			{#if paidOpenRouter}
				<Callout tone="caution" title="This model is not free" text="Every request uses your OpenRouter credit. Models marked Free do not." />
			{/if}
		</div>
	{/snippet}
</SettingsRow>

<style>
	.full {
		flex: 1;
		width: 100%;
	}
	.col {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.line {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-height: 2rem;
	}
	.line input {
		flex: 1;
	}
	.between {
		justify-content: space-between;
		align-items: flex-start;
		min-height: 0;
	}
	.ok {
		flex: 1;
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		color: var(--st-found);
		font-weight: 500;
	}
	.key {
		align-self: flex-start;
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
	}
	.note {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.note.err {
		color: var(--caution);
	}
</style>
