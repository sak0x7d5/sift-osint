<!--
	The rows a model on this PC needs: the folder with the model files, the
	llama-server program, then the model itself. "Find models" asks the engine
	(ai_discover) to use a llama-server that already answers or to start one,
	and to list what it offers. A server started here is stopped when this
	leaves the page. Every failure says what to do about it, next to the row
	it belongs to. Model names are text only.
-->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { app } from '#lib/app-state.svelte.ts';
	import { aiDiscover, aiSetupClose, dataSource, openExternal, pickFile, pickFolder, toAppError } from '#lib/api/client.ts';
	import type { AiDiscovery, AppError } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import type { Draft, SettingKey } from '#lib/settings.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import ModelPicker from './ModelPicker.svelte';
	import SettingsRow from './SettingsRow.svelte';

	type Props = {
		draft: Draft;
		/** Where llama-server answers; `addressFixed` when the environment says so. */
		address: string;
		addressFixed: boolean;
		edited: (key: SettingKey) => boolean;
		disabled: boolean;
		onSet: (values: Partial<Draft>) => void;
	};
	let { draft, address, addressFixed, edited, disabled, onSet }: Props = $props();

	const p = uniquePrefix('local-ai');
	const RELEASES = 'https://github.com/ggml-org/llama.cpp/releases';
	const NEEDS_APP = 'Needs the desktop app.';
	const engine = dataSource('ai_discover') === 'engine';
	const canPick = dataSource('pick_folder') === 'engine';
	const canFind = $derived(engine && app.status?.capabilities.ai === true);

	const model = $derived(String(draft['ai.model'] ?? ''));
	const folder = $derived(draft['ai.models_dir'] === null ? null : String(draft['ai.models_dir']));
	const program = $derived(draft['ai.server_binary'] === null ? null : String(draft['ai.server_binary']));

	onDestroy(() => {
		if (engine) void aiSetupClose().catch(() => {});
	});

	let busy = $state(false);
	let found = $state<AiDiscovery | null>(null);
	let failure = $state<AppError | null>(null);
	let lastLines = $state<string[]>([]);

	async function find() {
		if (!canFind || busy) return;
		busy = true;
		found = null;
		failure = null;
		lastLines = [];
		try {
			const result = await aiDiscover(
				{ base_url: address, models_dir: folder ?? undefined, server_binary: program ?? undefined },
				(event) => {
					if (event.type === 'server_output') lastLines = [...lastLines.slice(-19), event.line];
				}
			);
			found = result;
			if (!addressFixed) onSet({ 'ai.base_url': result.endpoint });
			const first = result.models[0]?.id;
			if (model === '' && first) onSet({ 'ai.model': first });
		} catch (error) {
			const e = toAppError(error);
			// Cancelled by the button, or by leaving the page: not a failure.
			if (e.code !== 'cancelled') failure = e;
		} finally {
			busy = false;
		}
	}

	/** Stop waiting for llama-server; one that was being started is stopped with it. */
	function cancelFind() {
		if (busy) void aiSetupClose().catch(() => {});
	}

	function fail(error: unknown) {
		const e = toAppError(error);
		toasts.show('error', e.message, e.detail);
	}

	async function browse(purpose: 'models_dir' | 'server_binary') {
		try {
			const result = purpose === 'models_dir' ? await pickFolder(purpose) : await pickFile(purpose);
			if (!('path' in result)) return;
			onSet(purpose === 'models_dir' ? { 'ai.models_dir': result.path } : { 'ai.server_binary': result.path });
			// What was listed came from the old folder or program.
			found = null;
			failure = null;
		} catch (error) {
			fail(error);
		}
	}

	async function releases() {
		try {
			await openExternal(RELEASES);
		} catch (error) {
			fail(error);
		}
	}

	async function copy(text: string) {
		try {
			await navigator.clipboard.writeText(text);
			toasts.show('success', 'Details copied');
		} catch {
			toasts.show('error', 'Cannot copy to the clipboard here.');
		}
	}

	const details = $derived(lastLines.length > 0 ? lastLines.join('\n') : (failure?.detail ?? ''));
	const problem = $derived.by(() => {
		switch (failure?.code) {
			case undefined:
				return null;
			case 'ai_server_not_found':
				return {
					title: 'llama-server was not found',
					text: 'It is a separate, free download from the llama.cpp project. Download it, unpack it, then choose llama-server.exe with Browse above.'
				};
			case 'ai_no_models':
				return {
					title: 'No models found',
					text: folder
						? `There is no .gguf file in ${folder} or the folders inside it. Choose the folder that holds your models.`
						: 'Choose the folder that holds your .gguf model files.'
				};
			case 'ai_endpoint_unreachable':
			case 'ai_model_failed':
				return {
					title: 'llama-server is not answering',
					text: `${address} gave no answer within 90 seconds. It may still be loading a large model, or it may have stopped.`
				};
			default:
				return { title: 'The models could not be listed', text: failure?.message ?? '' };
		}
	});
	const listed = $derived(found !== null && found.models.length > 0);
	const chosenMissing = $derived(listed && model !== '' && !found?.models.some((m) => m.id === model));
</script>

<SettingsRow label="Models folder" help="The folder with your .gguf files." labelled="by" changed={edited('ai.models_dir')}>
	{#snippet control(row)}
		<span class="path" class:unset={folder === null}>{folder ?? 'Not chosen'}</span>
		<button type="button" disabled={disabled || !canPick} aria-describedby={canPick ? undefined : domId(row, 3)} onclick={() => browse('models_dir')}
			><Icon name="folder" />Browse</button
		>
		{#if !canPick}<span class="visually-hidden" id={domId(row, 3)}>{NEEDS_APP}</span>{/if}
	{/snippet}
</SettingsRow>

<SettingsRow
	label="llama-server"
	help="The program that runs the model."
	labelled="by"
	changed={edited('ai.server_binary')}
>
	{#snippet control(row)}
		<span class="path" class:unset={program === null}>{program ?? 'Automatic'}</span>
		<button type="button" disabled={disabled || !canPick} aria-describedby={canPick ? undefined : domId(row, 3)} onclick={() => browse('server_binary')}
			><Icon name="folder" />Browse</button
		>
		{#if !canPick}<span class="visually-hidden" id={domId(row, 3)}>{NEEDS_APP}</span>{/if}
	{/snippet}
</SettingsRow>

<SettingsRow label="Model" labelled="by" changed={edited('ai.model')}>
	{#snippet control(row)}
		<span class="path" class:unset={model === ''}>{model === '' ? 'Not chosen' : model}</span>
		<button type="button" class:primary={model === '' && !listed} disabled={disabled || !canFind || busy} aria-describedby={canFind ? undefined : domId(row, 3)} onclick={find}
			><Icon name="search" />{busy ? 'Looking…' : 'Find models'}</button
		>
		{#if busy}<button type="button" onclick={cancelFind}><Icon name="square" />Cancel</button>{/if}
		{#if !canFind}<span class="visually-hidden" id={domId(row, 3)}>{NEEDS_APP}</span>{/if}
	{/snippet}
</SettingsRow>

<div class="result" role="status">
	{#if !canFind}
		<p class="note">Choosing a model on this PC needs the desktop app.</p>
	{:else if busy}
		<p class="note">Looking for models. This can take up to 90 seconds.</p>
	{:else if problem}
		<Callout tone="danger" title={problem.title} text={problem.text}>
			{#if failure?.code === 'ai_server_not_found'}
				<div class="row"><button type="button" onclick={releases}>Download llama-server<Icon name="arrow-up-right" /></button></div>
			{:else if failure?.code !== 'ai_no_models'}
				<div class="row"><button type="button" onclick={find}><Icon name="refresh-cw" />Try again</button></div>
			{/if}
			{#if details && (failure?.code === 'ai_endpoint_unreachable' || failure?.code === 'ai_model_failed')}
				<details class="det">
					<summary><Icon name="chevron-right" />Details</summary>
					<pre class="raw wrap-anywhere">{details}</pre>
					<button type="button" class="sm" onclick={() => copy(details)}><Icon name="copy" />Copy details</button>
				</details>
			{/if}
		</Callout>
	{:else if found && !listed}
		<Callout
			tone="caution"
			title="Your llama-server is running but offers no models"
			text="You started it yourself, and it looks one folder below the one it was given. Restart it with the right folder, or close it and let sift start its own."
		/>
	{:else if found}
		<p class="note" id={domId(p, 0)}>
			{plural(found.models.length, 'model')} found{found.adopted ? ` in the llama-server already running at ${found.endpoint}` : ''}.{#if chosenMissing}&nbsp;{model} is not one of them.{/if}
		</p>
		<ModelPicker models={found.models} selected={model} onChoose={(id) => onSet({ 'ai.model': id })} />
	{/if}
</div>

<style>
	.path {
		flex: 1;
		min-width: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-1);
		overflow-wrap: anywhere;
	}
	.path.unset {
		font-family: var(--font-sans);
		font-size: var(--t-body);
		color: var(--ink-2);
	}
	.result {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		padding: var(--s-3) var(--s-4) var(--s-4);
	}
	.result:empty {
		display: none;
	}
	.note {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.row {
		margin-top: var(--s-2);
		display: flex;
		gap: var(--s-2);
		flex-wrap: wrap;
	}
	.raw {
		margin: var(--s-2) 0;
		padding: var(--s-3);
		background: var(--bg);
		border: 1px solid var(--line);
		border-radius: var(--r-1);
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
		color: var(--ink-2);
		white-space: pre-wrap;
	}
	.det summary {
		cursor: pointer;
		color: var(--ink-2);
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
	}
	.det[open] summary :global(.icon) {
		transform: rotate(90deg);
	}
</style>
