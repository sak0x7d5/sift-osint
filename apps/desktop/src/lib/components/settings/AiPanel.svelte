<!--
	Settings → AI model. One question first, where the AI runs, as two cards;
	then only the rows that place needs (LocalRows, CloudRows), and "Advanced"
	for what is filled in already. Everything here is part of the page's one
	draft and is kept by the page's one Save. The exception is an API key: it
	goes to the Windows credential store as soon as it is added, never into the
	draft. Changing the place keeps what was entered for the other one.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { cloudState, revokeCloudConsent, toAppError } from '#lib/api/client.ts';
	import type { CloudState } from '#lib/api/types.ts';
	import { cloudProvider, endpointHost, providerLabel } from '#lib/ai/providers.ts';
	import { LOCAL_PROVIDER, sameValue, valueLabel, type Draft, type SettingKey } from '#lib/settings.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import OptionCard from './OptionCard.svelte';
	import SettingsRow from './SettingsRow.svelte';
	import LocalRows from './LocalRows.svelte';
	import CloudRows from './CloudRows.svelte';

	type Props = {
		draft: Draft;
		saved: Draft;
		defaults: Draft;
		readOnly: boolean;
		/** LLAMA_SERVER_BASE_URL, which wins over the saved address of a model on this PC. */
		envBase?: string;
		addressProblem: string | null;
		/** Bumped by the page when it records or needs a fresh look at the consent. */
		consentTick: number;
		/** What is still missing before this can be saved. The page reads it. */
		missing: string | null;
		onSet: (values: Partial<Draft>) => void;
		/** Open the consent question for what is saved. */
		onAgree: () => void;
	};
	let { draft, saved, defaults, readOnly, envBase, addressProblem, consentTick, missing = $bindable(), onSet, onAgree }: Props = $props();

	const p = uniquePrefix('ai');
	const place = uniquePrefix('ai-place');

	const provider = $derived(String(draft['ai.provider'] ?? LOCAL_PROVIDER));
	const cloud = $derived(provider !== LOCAL_PROVIDER);
	const savedProvider = $derived(String(saved['ai.provider'] ?? LOCAL_PROVIDER));
	const savedCloud = $derived(savedProvider !== LOCAL_PROVIDER);
	const inUse = $derived(String(saved['ai.model'] ?? ''));
	const address = $derived(String(draft['ai.base_url'] ?? '').trim());
	const preset = $derived(cloudProvider(provider));

	/** The address this provider starts with. */
	const usualAddress = $derived(cloud ? (preset?.defaultBaseUrl ?? '') : String(defaults['ai.base_url'] ?? ''));
	const ownAddress = $derived(cloud && preset?.defaultBaseUrl === null);
	const addressMoved = $derived(!sameValue('ai.base_url', draft['ai.base_url'], usualAddress));
	// Another provider changes several rows at once; the cards say so already.
	const edited = (key: SettingKey) => sameValue('ai.provider', provider, savedProvider) && !sameValue(key, draft[key], saved[key]);

	// ---- the two places

	type Choice = Pick<Draft, 'ai.provider' | 'ai.model' | 'ai.base_url'>;
	const choiceOf = (d: Draft): Choice => ({ 'ai.provider': d['ai.provider'], 'ai.model': d['ai.model'], 'ai.base_url': d['ai.base_url'] });
	let kept: { local?: Choice; cloud?: Choice } = {};

	function choosePlace(next: 'local' | 'cloud') {
		if ((next === 'cloud') === cloud) return;
		kept = cloud ? { ...kept, cloud: choiceOf(draft) } : { ...kept, local: choiceOf(draft) };
		const before = kept[next] ?? ((next === 'cloud') === savedCloud ? choiceOf(saved) : undefined);
		if (before) onSet(before);
		else if (next === 'local') onSet({ 'ai.provider': LOCAL_PROVIDER, 'ai.model': '', 'ai.base_url': defaults['ai.base_url'] });
		else chooseProvider('gemini');
	}

	function chooseProvider(id: string) {
		if (id === savedProvider) onSet(choiceOf(saved));
		// Another provider's model name means nothing here; its list refills it.
		else onSet({ 'ai.provider': id, 'ai.model': '', 'ai.base_url': cloudProvider(id)?.defaultBaseUrl ?? '' });
	}

	// ---- the key and the consent, for this provider at this address

	let access = $state<CloudState | null>(null);
	let accessSeq = 0;
	async function refreshAccess() {
		const seq = ++accessSeq;
		if (!cloud || addressProblem !== null) {
			access = null;
			return;
		}
		try {
			const state = await cloudState(provider, address);
			if (seq === accessSeq) access = state;
		} catch {
			if (seq === accessSeq) access = null;
		}
	}
	$effect(() => {
		void provider;
		void address;
		void consentTick;
		untrack(() => void refreshAccess());
	});

	const keyMissing = $derived(cloud && (preset?.keyRequired ?? true) && access !== null && !access.has_key);
	$effect(() => {
		missing = keyMissing ? 'Add your API key first.' : null;
	});

	const unchangedCloud = $derived(
		cloud && inUse !== '' && provider === savedProvider && sameValue('ai.base_url', draft['ai.base_url'], saved['ai.base_url'])
	);
	/** Saved, but the person has not agreed (or took it back): nothing is sent. */
	const paused = $derived(unchangedCloud && access !== null && !access.consented);
	const recipient = $derived(ownAddress || addressMoved ? endpointHost(address) || 'the service you choose' : providerLabel(provider));

	let withdrawing = $state(false);
	async function withdraw() {
		withdrawing = true;
		try {
			await revokeCloudConsent(provider, address);
			await refreshAccess();
			toasts.show('success', 'Permission withdrawn. Nothing more is sent until you agree again.');
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		} finally {
			withdrawing = false;
		}
	}

	let advanced = $state(false);
	const showAdvanced = $derived(advanced || (addressProblem !== null && !ownAddress) || (!cloud && envBase !== undefined));
</script>

{#snippet addressRow()}
	<SettingsRow
		label="Server address"
		help={ownAddress
			? "Where your service answers. Its own documentation calls this the base URL or endpoint."
			: cloud
				? `Filled in for ${providerLabel(provider)}. Change it only if your requests must go through another address.`
				: envBase
					? 'Set by the LLAMA_SERVER_BASE_URL environment variable. Unset it to edit the address here.'
					: 'Where llama-server answers on this PC. Change it only if you started yours on another port.'}
		changed={edited('ai.base_url')}
		resettable={!ownAddress && addressMoved && (cloud || !envBase)}
		resetText={`Reset server address to default (${usualAddress})`}
		defaultText={usualAddress}
		onReset={() => onSet({ 'ai.base_url': usualAddress })}
		disabled={readOnly}
		envVar={!cloud && envBase ? 'LLAMA_SERVER_BASE_URL' : undefined}
		problem={address === '' && ownAddress ? null : addressProblem}
	>
		{#snippet control(row)}
			<input
				class="address"
				type="url"
				id={domId(row, 0)}
				spellcheck="false"
				autocomplete="off"
				placeholder={ownAddress ? 'https://…/v1' : usualAddress}
				readonly={readOnly || (!cloud && !!envBase)}
				aria-invalid={addressProblem && address !== '' ? 'true' : undefined}
				aria-describedby={addressProblem ? domId(row, 2) : undefined}
				value={!cloud && envBase ? envBase : String(draft['ai.base_url'] ?? '')}
				oninput={(e) => onSet({ 'ai.base_url': e.currentTarget.value })}
			/>
		{/snippet}
	</SettingsRow>
{/snippet}

<div class="where">
	<div>
		<h3 id={domId(p, 1)}>Where should the AI run?</h3>
		<p class="help">
			It reads the pages a scan finds and builds the profile. It is optional: scans work without it.
		</p>
	</div>
	<div class="option-cards" role="radiogroup" aria-labelledby={domId(p, 1)}>
		<OptionCard
			name={place}
			value="local"
			checked={!cloud}
			disabled={readOnly}
			icon="cpu"
			title="On this PC"
			facts={[
				{ key: 'PRIVACY', value: 'nothing leaves this PC' },
				{ key: 'NEEDS', value: 'llama-server and a model file' },
				{ key: 'CHECKING', value: 'accounts are checked against what you know' }
			]}
			onChoose={() => choosePlace('local')}
		>
			{#snippet tag()}{#if !savedCloud && inUse}<Tag variant="ok"><Icon name="check" />In use</Tag>{/if}{/snippet}
			A model you downloaded reads the pages. The speed depends on your PC.
		</OptionCard>
		<OptionCard
			name={place}
			value="cloud"
			checked={cloud}
			disabled={readOnly}
			icon="globe"
			title="Cloud provider"
			facts={[
				{ key: 'PRIVACY', value: 'page text is sent to them' },
				{ key: 'NEEDS', value: 'an account and its API key' },
				{ key: 'CHECKING', value: 'not possible yet' }
			]}
			onChoose={() => choosePlace('cloud')}
		>
			{#snippet tag()}{#if paused}<Tag variant="caution" text="Paused" />{:else if savedCloud && inUse && (!cloud || provider === savedProvider)}<Tag variant="ok"><Icon name="check" />In use</Tag>{/if}{/snippet}
			A company such as Google or OpenRouter reads the pages on its own computers. Nothing to install.
		</OptionCard>
	</div>
</div>

{#if cloud}
	{#if paused}
		<Callout
			tone="danger"
			title="The AI is paused: you have not agreed to send page text"
			text={`sift sends nothing to ${recipient} until you agree.`}
		>
			{#snippet action()}<button type="button" disabled={readOnly} onclick={() => onAgree()}>Review and agree</button>{/snippet}
		</Callout>
	{:else}
		<Callout
			tone="caution"
			title={`Page text goes to ${recipient}`}
			text={unchangedCloud
				? 'You agreed to send the text of every page a scan finds. The usernames you search are often in it.'
				: 'The text of every page a scan finds is sent there, and the usernames you search are often in it. sift asks you to agree when you save.'}
		>
			{#snippet action()}
				{#if unchangedCloud && access?.consented}<button type="button" disabled={withdrawing || readOnly} onclick={withdraw}>Withdraw permission</button>{/if}
			{/snippet}
		</Callout>
	{/if}
{/if}

<div class="rows">
	{#if cloud}
		<CloudRows
			{provider}
			{address}
			addressOk={addressProblem === null}
			model={String(draft['ai.model'] ?? '')}
			modelEdited={edited('ai.model')}
			{access}
			{keyMissing}
			disabled={readOnly}
			onProvider={chooseProvider}
			onModel={(id) => onSet({ 'ai.model': id })}
			onKeyChange={refreshAccess}
			addressRow={ownAddress ? addressRow : undefined}
		/>
	{:else}
		<LocalRows {draft} address={envBase ?? address} addressFixed={envBase !== undefined} {edited} disabled={readOnly} {onSet} />
	{/if}
	<div class="adv">
		<button type="button" class="ghost sm" aria-expanded={showAdvanced} aria-controls={domId(p, 2)} onclick={() => (advanced = !showAdvanced)}
			><Icon name={showAdvanced ? 'chevron-down' : 'chevron-right'} />Advanced</button
		>
		<span class="help">{ownAddress ? 'Temperature. It works as it is.' : 'Server address and temperature. Both work as they are.'}</span>
	</div>
	<div class="adv-rows" id={domId(p, 2)} hidden={!showAdvanced}>
		{#if !ownAddress}{@render addressRow()}{/if}
		<SettingsRow
			label="Temperature"
			help="How much the answers may vary. 0.1 keeps facts steady."
			changed={edited('ai.temperature')}
			resettable={!sameValue('ai.temperature', draft['ai.temperature'], defaults['ai.temperature'])}
			resetText={`Reset temperature to default (${valueLabel('ai.temperature', defaults['ai.temperature'])})`}
			defaultText={valueLabel('ai.temperature', defaults['ai.temperature'])}
			onReset={() => onSet({ 'ai.temperature': defaults['ai.temperature'] })}
			disabled={readOnly}
		>
			{#snippet control(row)}
				<div class="rng">
					<input
						type="range"
						id={domId(row, 0)}
						min="0"
						max="1"
						step="0.1"
						disabled={readOnly}
						value={Number(draft['ai.temperature'] ?? 0.1)}
						oninput={(e) => onSet({ 'ai.temperature': Math.round(Number(e.currentTarget.value) * 10) / 10 })}
					/>
					<output for={domId(row, 0)} class="num">{valueLabel('ai.temperature', draft['ai.temperature'] ?? 0.1)}</output>
				</div>
			{/snippet}
		</SettingsRow>
	</div>
</div>

<style>
	.where {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.help {
		margin: 0.15rem 0 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.rows {
		display: flex;
		flex-direction: column;
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.adv {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
		padding: var(--s-2) var(--s-2);
		border-top: 1px solid var(--line);
	}
	.adv .help {
		margin: 0;
	}
	.adv-rows {
		border-top: 1px solid var(--line);
	}
	.adv-rows[hidden] {
		display: none;
	}
	.address {
		flex: 1 1 auto;
		width: 100%;
		font-family: var(--font-mono);
		font-size: var(--t-meta);
	}
	.address[readonly] {
		color: var(--ink-2);
		background: var(--raise-1);
	}
	.rng {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex: 1;
		min-height: 2rem;
	}
	.rng input {
		flex: 1;
		min-width: 0;
		accent-color: var(--primary);
	}
	.rng output {
		min-width: 2rem;
		text-align: right;
		font-family: var(--font-mono);
	}
</style>
