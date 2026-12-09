<!--
	Settings → Cloud provider: the opt-in alternative to a model on this PC.
	Provider, endpoint, model and API key. The key goes to the OS credential
	store through set_api_key and is never shown again: the page knows only
	"Key stored" (has_api_key). Saving asks for consent first, with the
	recipient and its host named, unless consent for that provider at that
	endpoint is already on file; Cancel saves nothing and sends nothing.
	The model field is a searchable list of what the provider offers
	(list_cloud_models, read with the stored key) and still takes free text.
	The first model of the curated list (lib/ai/recommended.ts) that the
	provider really lists is badged and filled in when the field is empty.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import {
		aiSave,
		cloudState,
		dataSource,
		deleteApiKey,
		grantCloudConsent,
		listCloudModels,
		revokeCloudConsent,
		setApiKey,
		toAppError
	} from '#lib/api/client.ts';
	import type { AppError, CloudModelListing, CloudState } from '#lib/api/types.ts';
	import { CLOUD_PROVIDERS, cloudProvider, consentSentence } from '#lib/ai/providers.ts';
	import { recommendedModel } from '#lib/ai/recommended.ts';
	import { chargesCredit, hasFreeFilter, listErrorText } from '#lib/ai/model-picker.ts';
	import Callout from '#lib/components/ui/Callout.svelte';
	import ToggleButton from '#lib/components/ui/ToggleButton.svelte';
	import CloudModelCombobox from '#lib/components/settings/CloudModelCombobox.svelte';
	import SubPage from '#lib/components/settings/SubPage.svelte';
	import CloudConsentDialog from '#lib/components/settings/CloudConsentDialog.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { toasts } from '#lib/components/toasts.svelte.ts';

	const p = uniquePrefix('cloud');
	const native = $derived(dataSource('set_api_key') === 'engine');

	const stored = $derived(app.settings?.values.ai ?? null);
	const storedCloud = $derived(stored && cloudProvider(stored.provider) ? stored : null);

	let provider = $state('gemini');
	let baseUrl = $state(CLOUD_PROVIDERS[0]?.defaultBaseUrl ?? '');
	let model = $state('');
	let keyInput = $state('');
	let access = $state<CloudState | null>(null);
	let busy = $state(false);
	let consentOpen = $state(false);

	// Start from what is saved, when a hosted provider is.
	let seeded = false;
	$effect(() => {
		if (seeded || !storedCloud) return;
		seeded = true;
		provider = storedCloud.provider;
		baseUrl = storedCloud.base_url;
		model = storedCloud.model;
	});

	function chooseProvider(id: string) {
		provider = id;
		baseUrl = cloudProvider(id)?.defaultBaseUrl ?? '';
		// Another provider's model name means nothing here; the list refills it.
		model = '';
		freeOnly = true;
	}

	const preset = $derived(cloudProvider(provider));
	const urlOk = $derived(/^https?:\/\/[^\s/]+/i.test(baseUrl.trim()));
	const keyNeeded = $derived((preset?.keyRequired ?? true) && !(access?.has_key ?? false));
	const canSave = $derived(urlOk && model.trim() !== '' && !keyNeeded && !busy);

	// ------------------------------------------------------- the model list
	let listings = $state.raw<CloudModelListing[] | null>(null);
	let listError = $state<AppError | null>(null);
	let listLoading = $state(false);
	// OpenRouter only: show the free models unless the user asks for all.
	let freeOnly = $state(true);
	let listSeq = 0;

	const keyed = $derived(access !== null && (access.has_key || preset?.keyRequired === false));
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
			if (model.trim() === '' && pick) model = pick;
		} catch (error) {
			if (seq !== listSeq) return;
			listings = null;
			listError = toAppError(error);
		} finally {
			if (seq === listSeq) listLoading = false;
		}
	}

	// Reloaded when the provider, the endpoint or the stored key changes;
	// the endpoint is typed, so a short pause first.
	$effect(() => {
		const id = provider;
		const url = baseUrl.trim();
		const ready = urlOk && keyed;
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
		if (!keyed) return (preset?.keyRequired ?? true) ? 'Add your API key to load the model list. You can also type the model name.' : 'Type the model name.';
		if (listLoading) return 'Loading the model list…';
		if (listError) return `${listErrorText(listError.code)} Type the model name instead.`;
		if (listings && listings.length === 0) return 'This provider does not list its models. Type the model name.';
		if (listings) return `${listings.length} models listed. Pick one or type a name.`;
		return 'Type the model name.';
	});

	async function refreshState() {
		if (!urlOk) return;
		try {
			access = await cloudState(provider, baseUrl.trim());
		} catch {
			access = null;
		}
	}
	$effect(() => {
		void provider;
		void baseUrl;
		void refreshState();
	});

	function fail(error: unknown) {
		const e = toAppError(error);
		toasts.show('error', e.message, e.detail);
	}

	async function storeKey() {
		if (keyInput.trim() === '') return;
		busy = true;
		try {
			await setApiKey(provider, keyInput);
			// The field is cleared at once: the key is never kept in the page.
			keyInput = '';
			await refreshState();
			toasts.show('success', 'Key stored');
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
			await refreshState();
		} catch (error) {
			fail(error);
		} finally {
			busy = false;
		}
	}

	async function save() {
		if (!canSave) return;
		if (!access?.consented) {
			consentOpen = true;
			return;
		}
		await commit();
	}

	async function accept() {
		busy = true;
		try {
			access = await grantCloudConsent(provider, baseUrl.trim());
			consentOpen = false;
		} catch (error) {
			busy = false;
			fail(error);
			return;
		}
		busy = false;
		await commit();
	}

	async function commit() {
		busy = true;
		try {
			const view = await aiSave({ provider, model: model.trim(), base_url: baseUrl.trim() });
			app.setSettings(view);
			await app.refreshStatus();
			toasts.show('success', `Using ${preset?.label ?? provider}`);
			void goto(to('/settings?group=ai'));
		} catch (error) {
			fail(error);
		} finally {
			busy = false;
		}
	}

	async function withdraw() {
		busy = true;
		try {
			access = await revokeCloudConsent(provider, baseUrl.trim());
			toasts.show('success', 'Consent withdrawn. Nothing more is sent until you agree again.');
		} catch (error) {
			fail(error);
		} finally {
			busy = false;
		}
	}
</script>

<SubPage group="ai" title="Cloud provider" meta="Optional. A hosted model reads found profiles instead of one on your PC.">
	<Callout
		tone="caution"
		title="Page text leaves this PC"
		text="With a cloud provider, the text of every found profile is sent to that provider to be read. A model on your own PC sends nothing anywhere."
	/>
	{#if !native}
		<Callout title="Cloud providers need the desktop app" text="Keys go to the Windows credential store, which a plain browser cannot reach." />
	{/if}

	<div class="form">
		<label for={domId(p, 0)}>Provider</label>
		<select id={domId(p, 0)} value={provider} onchange={(e) => chooseProvider(e.currentTarget.value)} disabled={busy}>
			{#each CLOUD_PROVIDERS as option (option.id)}
				<option value={option.id}>{option.label}</option>
			{/each}
		</select>

		<label for={domId(p, 1)}>Endpoint</label>
		<div>
			<input
				id={domId(p, 1)}
				type="url"
				spellcheck="false"
				autocomplete="off"
				bind:value={baseUrl}
				aria-invalid={!urlOk}
				aria-describedby={domId(p, 2)}
				disabled={busy}
			/>
			<p class="meta" id={domId(p, 2)}>{urlOk ? 'Where requests go. Consent is per provider and endpoint.' : 'An http or https address.'}</p>
		</div>

		<label for={domId(p, 3)}>Model</label>
		<div>
			<CloudModelCombobox
				bind:value={model}
				{provider}
				{listings}
				{recommended}
				{freeOnly}
				inputId={{ prefix: p, n: 3 }}
				describedBy={{ prefix: p, n: 6 }}
				disabled={busy}
			/>
			<div class="row note">
				<p class="meta" id={domId(p, 6)} class:err={listError !== null}>{listNote}</p>
				{#if hasFreeFilter(provider) && listings && listings.length > 0}
					<ToggleButton size="sm" label="Free only" pressed={freeOnly} onToggle={() => (freeOnly = !freeOnly)} />
				{/if}
			</div>
			{#if paidOpenRouter}
				<Callout
					tone="caution"
					title="This model is not free"
					text="It will charge your OpenRouter credit for every request. Models marked Free do not."
				/>
			{/if}
		</div>

		<label for={domId(p, 4)}>API key</label>
		<div>
			{#if access?.has_key}
				<div class="row">
					<span class="stored">Key stored</span>
					<button type="button" class="sm" disabled={busy} onclick={removeKey}>Remove key</button>
				</div>
			{:else}
				<div class="row">
					<input
						id={domId(p, 4)}
						type="password"
						autocomplete="off"
						spellcheck="false"
						bind:value={keyInput}
						disabled={busy || !native}
						aria-describedby={domId(p, 5)}
					/>
					<button type="button" disabled={busy || !native || keyInput.trim() === ''} onclick={storeKey}>Store key</button>
				</div>
			{/if}
			<p class="meta" id={domId(p, 5)}>
				{preset?.keyRequired === false
					? 'Optional for this endpoint. Kept in the Windows credential store, never in your settings file.'
					: 'Kept in the Windows credential store, never in your settings file, and never shown again.'}
			</p>
		</div>
	</div>

	{#if access?.consented}
		<p class="meta">You agreed: {consentSentence(provider, baseUrl.trim())}</p>
	{/if}

	<div class="row">
		<button type="button" class="primary" disabled={!canSave || !native} onclick={save}>Use this provider</button>
		<button type="button" onclick={() => void goto(to('/settings?group=ai'))}>Cancel</button>
		{#if access?.consented}
			<button type="button" disabled={busy} onclick={withdraw}>Withdraw consent</button>
		{/if}
	</div>
	<p class="meta">To go back to a model on your PC, use Model setup. Only the AI section of your settings is saved.</p>
</SubPage>

<CloudConsentDialog
	open={consentOpen}
	{provider}
	baseUrl={baseUrl.trim()}
	{busy}
	onAccept={accept}
	onCancel={() => (consentOpen = false)}
/>

<style>
	.form {
		display: grid;
		grid-template-columns: max-content minmax(0, 32rem);
		gap: var(--s-3) var(--s-4);
		align-items: start;
	}
	.form label {
		color: var(--ink-2);
		padding-top: var(--s-2);
	}
	.form input,
	.form select {
		width: 100%;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.row input {
		flex: 1 1 16rem;
	}
	.note {
		justify-content: space-between;
		flex-wrap: nowrap;
		align-items: flex-start;
	}
	.meta.err {
		color: var(--warning);
	}
	.stored {
		font: 500 var(--t-meta) / 1.4 var(--font-mono);
		text-transform: uppercase;
		color: var(--st-found);
	}
	.meta {
		margin: var(--s-1) 0 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
