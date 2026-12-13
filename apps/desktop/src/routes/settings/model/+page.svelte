<!--
	Settings → Model setup (TAURI_UI_DESIGN.md 7.6, plan 3.7). The four-step
	stepper: find a running server → find llama-server and a models folder →
	start it and list the models → pick one. Step 1 says what the saved
	settings already name (app_status.ai). Driven by the engine: ai_discover
	(adopt or start llama-server, list its models), pick_folder / pick_file
	(native dialogs in Rust), ai_save (only [ai], provider llamacpp) and
	ai_setup_close (Cancel while it waits, and on leaving the page, saved or
	not: it cancels a discovery in flight and stops a server setup started).
-->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import { aiDiscover, aiSave, aiSetupClose, dataSource, openExternal, pickFile, pickFolder, toAppError } from '#lib/api/client.ts';
	import type { AiDiscovery, AppError } from '#lib/api/types.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import SubPage from '#lib/components/settings/SubPage.svelte';
	import Stepper, { type Step } from '#lib/components/settings/Stepper.svelte';
	import ModelPicker from '#lib/components/settings/ModelPicker.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { ENGINE_REASON } from '#lib/settings.ts';
	import { toasts } from '#lib/components/toasts.svelte.ts';

	const p = uniquePrefix('model-setup');
	// A server this setup started is stopped when setup ends, saved or not.
	onDestroy(() => {
		if (dataSource('ai_setup_close') === 'engine') void aiSetupClose().catch(() => {});
	});
	const canSetup = $derived(dataSource('ai_discover') === 'engine' && app.status?.capabilities.ai === true);
	const canPick = dataSource('pick_folder') === 'engine';
	const RELEASES = 'https://github.com/ggml-org/llama.cpp/releases';

	const ai = $derived(app.status?.ai);
	const stored = $derived(app.settings?.values.ai ?? null);
	const endpoint = $derived(ai?.base_url ?? stored?.base_url ?? app.settings?.defaults.ai?.base_url ?? 'http://127.0.0.1:8080');

	let serverBinary = $state<string | null>(null);
	let modelsDir = $state<string | null>(null);
	$effect(() => {
		serverBinary = stored?.server_binary ?? null;
		modelsDir = stored?.models_dir ?? null;
	});

	let busy = $state(false);
	let lastLines = $state<string[]>([]);
	let found = $state<AiDiscovery | null>(null);
	let failure = $state<AppError | null>(null);
	let choice = $state<string | null>(null);

	async function discover() {
		if (!canSetup || busy) return;
		busy = true;
		failure = null;
		lastLines = [];
		try {
			found = await aiDiscover(
				{ base_url: endpoint, models_dir: modelsDir ?? undefined, server_binary: serverBinary ?? undefined },
				(event) => {
					if (event.type === 'server_output') lastLines = [...lastLines.slice(-19), event.line];
				}
			);
			choice = found.models.find((m) => m.selected)?.id ?? found.models[0]?.id ?? null;
		} catch (error) {
			const e = toAppError(error);
			// Cancelled by the button (or by leaving the page): not a failure.
			if (e.code !== 'cancelled') failure = e;
		} finally {
			busy = false;
		}
	}

	/** Stop a discovery still waiting for its server (up to 90 s); a server it
	 * was starting is stopped with it. */
	function cancelDiscover() {
		if (busy) void aiSetupClose().catch(() => {});
	}

	async function use() {
		if (!found || !choice) return;
		try {
			const view = await aiSave({ model: choice, base_url: found.endpoint, models_dir: modelsDir ?? undefined, server_binary: serverBinary ?? undefined });
			app.setSettings(view);
			await aiSetupClose().catch(() => {});
			toasts.show('success', `Using ${choice}`);
			void goto(to('/settings?group=ai'));
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}

	async function browse(purpose: 'models_dir' | 'server_binary') {
		try {
			const result = purpose === 'models_dir' ? await pickFolder(purpose) : await pickFile(purpose);
			if ('path' in result) {
				if (purpose === 'models_dir') modelsDir = result.path;
				else serverBinary = result.path;
			}
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}

	async function releases() {
		try {
			await openExternal(RELEASES);
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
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

	const KNOWN = ['ai_server_not_found', 'ai_no_models', 'ai_endpoint_unreachable', 'ai_model_failed'];
	const code = $derived(failure && KNOWN.includes(failure.code) ? failure.code : undefined);
	const steps: Step[] = $derived.by(() => {
		const s1: Step = found
			? {
					title: 'Find a running server',
					summary: found.adopted
						? `A server is already answering at ${found.endpoint}, so sift uses it.`
						: `Checked ${endpoint}/health. Nothing answered, so sift will start its own server.`,
					state: 'done'
				}
			: {
					title: 'Find a running server',
					summary: ai?.configured && ai.model
						? `Your settings name ${ai.model} at ${endpoint}. sift checks ${endpoint}/health first.`
						: `sift checks ${endpoint}/health first. A server already answering is used as it is.`,
					state: failure && code === undefined ? 'error' : code === undefined ? 'current' : 'done'
				};
		const paths = `llama-server ${serverBinary ? `at ${serverBinary}` : 'not chosen'}, models ${modelsDir ? `in ${modelsDir}` : 'folder not chosen'}.`;
		const s2: Step =
			code === 'ai_server_not_found'
				? { title: 'Find llama-server and a models folder', summary: 'llama-server was not found.', state: 'error' }
				: code === 'ai_no_models' && !found
					? { title: 'Find llama-server and a models folder', summary: paths, state: 'error' }
					: found
						? { title: 'Find llama-server and a models folder', summary: found.adopted ? 'Not needed for a server that is already running.' : paths, state: 'done' }
						: {
								title: 'Find llama-server and a models folder',
								summary: serverBinary || modelsDir ? paths : 'Both are needed to start a server.',
								state: 'pending',
								open: true
							};
		const s3: Step =
			code === 'ai_endpoint_unreachable' || code === 'ai_model_failed'
				? { title: 'Start it and list the models', summary: 'Started the server, then waited 90 seconds.', state: 'error' }
				: found
					? {
							title: 'Start it and list the models',
							summary: found.models.length === 0 ? 'The server answered, but listed nothing.' : `${found.mode === 'router' ? 'Router mode' : 'One model'}: ${found.models.length} listed.`,
							state: found.models.length === 0 ? 'error' : 'done'
						}
					: { title: 'Start it and list the models', summary: 'sift starts a server in router mode, so every model in the folder is on offer.', state: 'pending' };
		const s4: Step = {
			title: 'Pick a model',
			summary: 'Choose the model that reads found profiles.',
			state: found && found.models.length > 0 ? 'current' : 'pending'
		};
		return [s1, s2, s3, s4];
	});
</script>

<SubPage group="ai" title="Model setup" meta="AI runs on a model on your own PC. Nothing is sent anywhere else.">
	{#if !canSetup}
		<Callout
			title="AI setup arrives in a later version"
			text="Scanning, the library and your saved results all work without it. When it arrives, it will run a model on your own PC, and nothing is sent anywhere else."
		/>
	{/if}

	<Stepper label="Model setup steps" {steps}>
		{#snippet body(i)}
			{#if i === 0}
				{#if failure && code === undefined}<Callout tone="danger" alert title="Model setup stopped" text={failure.message} />{/if}
				<div class="row">
					<button type="button" class="primary" disabled={!canSetup || busy} aria-describedby={canSetup ? undefined : domId(p, 0)} onclick={discover}
						>{busy ? 'Checking…' : 'Check and list models'}</button
					>
					{#if busy}<button type="button" onclick={cancelDiscover}><Icon name="square" />Cancel</button>{/if}
					<span class="meta" id={domId(p, 0)}>{canSetup ? 'Waits up to 90 seconds.' : ENGINE_REASON}</span>
				</div>
			{:else if i === 1 && code === 'ai_server_not_found'}
				<Callout
					tone="danger"
					alert
					title="No llama-server found"
					text="llama-server is the program that runs a model on your own PC. It is a separate download from the llama.cpp project. sift looked in your saved location and on your PATH."
				>
					<div class="row">
						<button type="button" class="primary" disabled={!canPick} onclick={() => browse('server_binary')}><Icon name="folder" />Browse for it</button>
						<button type="button" onclick={releases}><Icon name="arrow-up-right" />Open the releases page</button>
						<span class="meta">Opens in your browser</span>
					</div>
				</Callout>
			{:else if i === 1 && code !== 'ai_no_models'}
				<!-- Shown while step 01 is still current: the paths are this step's,
				     disabled with their reason until a picker can answer. -->
				<dl class="kvl">
					<dt>llama-server</dt>
					<dd class="path">{serverBinary ?? 'not chosen'}</dd>
					<dd>
						<button type="button" class="sm" disabled={!canPick} aria-describedby={canPick ? undefined : domId(p, 1)} onclick={() => browse('server_binary')}
							><Icon name="folder" />Browse</button
						>
					</dd>
					<dt>Models folder</dt>
					<dd class="path">{modelsDir ?? 'not chosen'}</dd>
					<dd>
						<button type="button" class="sm" disabled={!canPick} aria-describedby={canPick ? undefined : domId(p, 1)} onclick={() => browse('models_dir')}
							><Icon name="folder" />Browse</button
						>
					</dd>
				</dl>
				{#if !canPick}<span class="meta" id={domId(p, 1)}>{ENGINE_REASON}</span>{/if}
			{:else if i === 1}
				<Callout
					tone="caution"
					alert
					title="No models found in this folder"
					text={`sift looked in ${modelsDir ?? 'the folder'} and every folder inside it. A model is a .gguf file. Pick the folder that holds them.`}
				>
					<div class="row"><button type="button" class="primary" disabled={!canPick} onclick={() => browse('models_dir')}><Icon name="folder" />Change models folder…</button></div>
				</Callout>
			{:else if i === 2 && found && found.models.length === 0}
				<Callout
					tone="caution"
					alert
					title="Your llama-server is running but offers no models"
					text="You started it yourself in router mode, and router mode only finds models inside folders one level below the folder it was given. If it was pointed one level too high it serves nothing, and says so only in its own output. Restart it with the right folder, or let sift start its own server."
				>
					<div class="row"><button type="button" onclick={discover}><Icon name="refresh-cw" />Check again</button></div>
				</Callout>
			{:else if i === 2}
				<Callout
					tone="danger"
					alert
					title="The server is not answering"
					text={`${endpoint} did not reply within 90 seconds. It may still be loading a large model, or it may have stopped.`}
				>
					<div class="row"><button type="button" class="primary" onclick={discover}><Icon name="refresh-cw" />Try again</button></div>
					{#if lastLines.length > 0 || failure?.detail}
						<details class="det">
							<summary><Icon name="chevron-right" />Details</summary>
							<pre class="raw wrap-anywhere">{lastLines.length > 0 ? lastLines.join('\n') : failure?.detail}</pre>
							<div class="row">
								<button type="button" class="sm" onclick={() => copy(lastLines.length > 0 ? lastLines.join('\n') : (failure?.detail ?? ''))}
									><Icon name="copy" />Copy details</button
								>
							</div>
						</details>
					{/if}
				</Callout>
			{:else if i === 3 && found}
				<ModelPicker models={found.models} selected={choice} onChoose={(id) => (choice = id)} onChangeFolder={() => browse('models_dir')} changeFolderDisabled={!canPick} />
				<p class="meta">
					{found.models.length} models found{modelsDir ? ` in ${modelsDir}` : ''}. A model that cannot turn thinking off is allowed: it works, but answers more slowly.
				</p>
				<div class="row">
					<button type="button" class="primary" disabled={!choice} onclick={use}>Use {choice ?? 'a model'}</button>
					<button type="button" onclick={() => void goto(to('/settings?group=ai'))}>Cancel</button>
				</div>
			{/if}
		{/snippet}
	</Stepper>
	<p class="meta">A server that sift starts is stopped when setup ends. Only the AI section of your settings is saved.</p>
</SubPage>

<style>
	.row {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.kvl {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr) auto;
		gap: var(--s-2) var(--s-3);
		align-items: center;
		margin: 0;
	}
	.kvl dt {
		color: var(--ink-2);
	}
	.kvl dd {
		margin: 0;
		min-width: 0;
	}
	.path {
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-1);
		overflow-wrap: anywhere;
	}
	.raw {
		margin: var(--s-2) 0 0;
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
</style>
