<!--
	Settings (TAURI_UI_DESIGN.md 7.4, TAURI_UI_PLAN.md 3.4). Real tabs, one
	group at a time, the group in the URL (?group=). One draft for every
	group, so switching tabs never drops an edit; the shared save bar counts
	the changes. Theme and density preview live; leaving with changes asks
	first and, if discarded, puts the saved theme and density back (carried).

	Inside the app Save writes the real config file (save_settings merges
	only the changed keys) and says where. In a plain browser it saves to the
	sample settings.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { to, routeUrl } from '#lib/route.ts';
	import { page } from '$app/state';
	import { app } from '#lib/app-state.svelte.ts';
	import {
		checkUpdate,
		dataSource,
		getCalibrations,
		getSettings,
		openExternal,
		pickFolder,
		revealPath,
		saveSettings,
		toAppError
	} from '#lib/api/client.ts';
	import type { AppError, CalibrationRow, RevealTarget, SettingsView, TransportChoice, UpdateCheck } from '#lib/api/types.ts';
	import { applyTheme, resolveTheme, type ThemeName } from '#lib/themes/index.ts';
	import { hasModKey } from '#lib/platform.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import { consentSentence, providerLabel } from '#lib/ai/providers.ts';
	import {
		DEFAULT_DENSITY,
		ENGINE_REASON,
		GROUPS,
		changedKeys,
		dirtyGroups,
		draftFrom,
		parseGroup,
		patchFor,
		resetLabel,
		resolveDensity,
		sameValue,
		tierCounts,
		unsavedLabel,
		urlProblem,
		valueLabel,
		withValue,
		type Draft,
		type GroupId,
		type SettingKey,
		type SettingValue
	} from '#lib/settings.ts';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import Switch from '#lib/components/ui/Switch.svelte';
	import Skeleton from '#lib/components/ui/Skeleton.svelte';
	import SettingsNav from '#lib/components/settings/SettingsNav.svelte';
	import SettingsRow from '#lib/components/settings/SettingsRow.svelte';
	import SaveBar from '#lib/components/settings/SaveBar.svelte';
	import ThemeGallery from '#lib/components/settings/ThemeGallery.svelte';
	import TransportCards from '#lib/components/settings/TransportCards.svelte';
	import UpdateDialog from '#lib/components/settings/UpdateDialog.svelte';
	import { applyDensity, saveMode } from '#lib/components/settings/session.svelte.ts';
	import { toasts } from '#lib/components/toasts.svelte.ts';

	const tabs = uniquePrefix('settings-tab');
	const panel = uniquePrefix('settings-panel');
	const reasons = uniquePrefix('settings-reason');

	const mode = saveMode();
	const group: GroupId = $derived(parseGroup(routeUrl(page.url).searchParams.get('group')));
	const view: SettingsView | null = $derived(app.settings);
	let loadError = $state<AppError | null>(null);
	let loading = $state(false);

	const saved: Draft | null = $derived(view ? draftFrom(view.values, view.defaults) : null);
	const defaults: Draft | null = $derived(view ? draftFrom(view.defaults, view.defaults) : null);
	let draft = $state<Draft | null>(null);

	// A new saved view (first load, a save) starts a fresh draft.
	$effect(() => {
		const next = saved;
		untrack(() => (draft = next));
	});

	const readOnly = $derived(view?.state === 'newer_version');
	const envBase = $derived(view?.env_overrides.base_url);
	const changes: SettingKey[] = $derived(draft && saved ? changedKeys(draft, saved) : []);
	const count = $derived(changes.length);
	const dirty = $derived(dirtyGroups(changes));

	const proxyProblem = $derived(draft ? urlProblem(draft['scan.proxy'], { optional: true }) : null);
	const endpointProblem = $derived(draft && !envBase ? urlProblem(draft['ai.base_url'], { optional: false }) : null);
	const blocked = $derived(
		proxyProblem ? 'Fix the proxy address first.' : endpointProblem ? 'Fix the endpoint address first.' : null
	);

	const savedTheme: ThemeName = $derived(resolveTheme(saved?.['output.theme']));
	const savedDensity = $derived(resolveDensity(saved?.['output.density']));
	const previewTheme: ThemeName = $derived(resolveTheme(draft?.['output.theme']));

	async function load() {
		loading = true;
		loadError = null;
		try {
			app.setSettings(await getSettings());
		} catch (error) {
			loadError = toAppError(error);
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (untrack(() => app.settings) === null) void load();
	});

	// ---- editing

	function set(key: SettingKey, value: SettingValue) {
		if (!draft || readOnly) return;
		draft = withValue(draft, key, value);
		if (key === 'output.theme') applyTheme(value, { remember: false });
		if (key === 'output.density') applyDensity(String(value));
	}

	function reset(key: SettingKey) {
		if (defaults) set(key, defaults[key]);
	}

	const changed = (key: SettingKey) => changes.includes(key);
	const away = (key: SettingKey) => !!draft && !!defaults && !sameValue(key, draft[key], defaults[key]);

	function revert() {
		draft = saved;
		applyTheme(savedTheme, { remember: false });
		applyDensity(savedDensity);
	}

	// Leaving the screen any way at all puts the saved theme and density back.
	$effect(() => {
		return () => {
			applyTheme(app.savedTheme, { remember: false });
			applyDensity(resolveDensity(app.settings?.values.output.density ?? DEFAULT_DENSITY));
		};
	});

	// ---- saving

	let saving = $state(false);

	async function save() {
		if (!draft || !saved || !view || count === 0 || saving || readOnly || blocked) return;
		const patch = patchFor(draft, saved);
		saving = true;
		try {
			const next = await saveSettings(patch);
			app.setSettings(next);
			toasts.show('success', mode === 'engine' ? `Saved to ${next.path}` : 'Saved to the sample settings. They reset when the page reloads.');
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', `Cannot save: ${e.message}`, e.detail);
		} finally {
			saving = false;
		}
	}

	function onKeydown(event: KeyboardEvent) {
		if (hasModKey(event) && !event.altKey && event.key.toLowerCase() === 's') {
			event.preventDefault();
			void save();
		}
	}

	// ---- tabs and leaving

	function selectGroup(id: GroupId) {
		void goto(to(`/settings?group=${id}`), { replace: true, reset: false });
	}

	let pendingLeave = $state<string | null>(null);
	let leaveConfirmed = false;

	beforeNavigate((navigation) => {
		if (count === 0 || leaveConfirmed || !navigation.to) return;
		const dest = routeUrl(navigation.to.url);
		if (dest.pathname === '/settings') return; // another tab of this page
		navigation.cancel();
		pendingLeave = dest.pathname + dest.search;
	});

	function discardAndLeave() {
		const target = pendingLeave;
		pendingLeave = null;
		revert();
		if (target) {
			leaveConfirmed = true;
			void goto(to(target)).finally(() => (leaveConfirmed = false));
		}
	}

	const leaveText = $derived.by(() => {
		const theme = changes.includes('output.theme');
		const others = count - (theme ? 1 : 0);
		if (theme && others === 0) return 'The theme you are previewing has not been saved.';
		if (theme) return `The theme you are previewing and ${plural(others, 'other change')} have not been saved.`;
		return `${plural(count, 'change')} ${count === 1 ? 'has' : 'have'} not been saved.`;
	});

	// ---- the read-only groups' data

	let calibrations = $state<CalibrationRow[] | null>(null);
	let calibrationError = $state<AppError | null>(null);
	$effect(() => {
		if (group !== 'calibration' || untrack(() => calibrations) !== null) return;
		getCalibrations()
			.then((rows) => (calibrations = rows))
			.catch((error) => (calibrationError = toAppError(error)));
	});
	const calCounts = $derived(calibrations ? tierCounts(calibrations) : null);

	const browserState = $derived(app.status?.browser?.state);
	const browserWord = $derived.by(() => {
		switch (browserState) {
			case 'installed':
				return 'Installed';
			case 'not_installed':
				return 'Not installed';
			case 'override':
				return 'Using your own browser';
			case 'override_missing':
				return 'Override missing';
			case 'unsupported':
				return 'Unsupported platform';
			default:
				return 'Not checked';
		}
	});

	async function reveal(which: RevealTarget) {
		try {
			await revealPath(which);
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}

	const canPick = dataSource('pick_folder') === 'engine';
	async function browseModels() {
		try {
			const result = await pickFolder('models_dir');
			if ('path' in result) set('ai.models_dir', result.path);
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}

	// ---- updates

	const canUpdate = $derived(dataSource('check_update') === 'engine' && app.status?.capabilities.updater === true);
	let update = $state<UpdateCheck | null>(null);
	let checking = $state(false);
	async function checkNow() {
		checking = true;
		try {
			const result = await checkUpdate(true);
			if (result.available) update = result;
			else toasts.show('success', `sift-osint ${result.current} is the newest version.`);
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		} finally {
			checking = false;
		}
	}

	const label = (key: SettingKey) => (defaults ? valueLabel(key, defaults[key]) : '');
	const resetText = (key: SettingKey) => (defaults ? resetLabel(key, defaults[key]) : '');
	const num = (value: SettingValue) => (typeof value === 'number' ? value : Number(value));
	const text = (value: SettingValue) => (value === null ? '' : String(value));
	const groupLabel = $derived(GROUPS.find((g) => g.id === group)?.label ?? '');
	const groupIndex = $derived(GROUPS.findIndex((g) => g.id === group));
</script>

<svelte:window onkeydown={onKeydown} />

<section class="screen">
	<header class="page-h">
		<h1 class="screen-title">Settings</h1>
		{#if view}
			{#if readOnly}
				<Tag variant="danger"><Icon name="lock" />Read-only</Tag>
			{:else if count > 0}
				<Tag variant="caution" text={unsavedLabel(count)} />
			{:else}
				<Tag variant="ok"><Icon name="check" />Saved</Tag>
			{/if}
		{/if}
	</header>

	<div class="set">
		<SettingsNav mode="tabs" current={group} onSelect={selectGroup} {dirty} tabPrefix={tabs} panelPrefix={panel} />

		<div class="set-main" role="tabpanel" id={domId(panel, 0)} aria-labelledby={domId(tabs, groupIndex)} tabindex="-1">
			<h2 class="visually-hidden">{groupLabel}</h2>

			{#if !view || !draft || !defaults}
				{#if loadError}
					<Callout tone="danger" title="Cannot read your settings" text={loadError.message}>
						{#snippet action()}<button type="button" onclick={load} disabled={loading}>Retry</button>{/snippet}
					</Callout>
				{:else}
					<Skeleton rows={6} label="Loading settings" />
				{/if}
			{:else}
				{#if readOnly}
					<Callout
						tone="danger"
						title="These settings were saved by a newer version"
						text="This version can read the file but will not change it, so nothing here can be edited and nothing gets overwritten. Update sift-osint to edit these settings."
					>
						{#snippet action()}
							<button type="button" disabled={!canUpdate || checking} aria-describedby={canUpdate ? undefined : domId(reasons, 0)} onclick={checkNow}
								><Icon name="download" />Check for updates</button
							>
						{/snippet}
						{#if !canUpdate}<span class="reason" id={domId(reasons, 0)}>Checking for updates needs the new engine.</span>{/if}
					</Callout>
				{:else if view.state === 'unreadable'}
					<Callout
						tone="caution"
						title="Using defaults"
						text="The settings file could not be read, so every value here is a default. Nothing has been written to it."
					>
						{#if app.status?.config.message}<span class="reason wrap-anywhere">{app.status.config.message}</span>{/if}
					</Callout>
				{/if}

				{#if group === 'scanning'}
					<div class="rows">
						<SettingsRow
							label="Transport"
							help="How pages are fetched. Results fetched in fast mode are marked fast check."
							labelled="by"
							wide
							changed={changed('scan.transport')}
							resettable={away('scan.transport')}
							resetText={resetText('scan.transport')}
							defaultText={label('scan.transport')}
							onReset={() => reset('scan.transport')}
							disabled={readOnly}
						>
							{#snippet helpRich()}How pages are fetched. Results fetched in fast mode are marked <Tag
									variant="caution"
									text="fast check"
								/>.{/snippet}
							{#snippet control(p)}
								<TransportCards
									value={draft?.['scan.transport'] as TransportChoice}
									labelPrefix={p}
									disabled={readOnly}
									onChange={(v) => set('scan.transport', v)}
									onCalibration={() => void goto(to('/settings/calibration'))}
								/>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Concurrency"
							help="How many sites are checked at once. Higher is faster and more likely to be rate-limited."
							changed={changed('scan.concurrency')}
							resettable={away('scan.concurrency')}
							resetText={resetText('scan.concurrency')}
							defaultText={label('scan.concurrency')}
							onReset={() => reset('scan.concurrency')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<select
									class="compact"
									id={domId(p, 0)}
									disabled={readOnly}
									value={num(draft?.['scan.concurrency'] ?? null)}
									onchange={(e) => set('scan.concurrency', Number(e.currentTarget.value))}
								>
									{#each view?.choices.concurrency ?? [] as n (n)}<option value={n}>{n}</option>{/each}
								</select>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Timeout"
							help="How long to wait for one site before giving up."
							changed={changed('scan.timeout')}
							resettable={away('scan.timeout')}
							resetText={resetText('scan.timeout')}
							defaultText={label('scan.timeout')}
							onReset={() => reset('scan.timeout')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<select
									class="compact"
									id={domId(p, 0)}
									disabled={readOnly}
									value={num(draft?.['scan.timeout'] ?? null)}
									onchange={(e) => set('scan.timeout', Number(e.currentTarget.value))}
								>
									{#each view?.choices.timeout ?? [] as n (n)}<option value={n}>{n} s</option>{/each}
								</select>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Proxy"
							help="Send site requests through this proxy. Leave empty to use the system proxy, if Windows has one, or go direct."
							changed={changed('scan.proxy')}
							resettable={away('scan.proxy')}
							resetText={resetText('scan.proxy')}
							defaultText={label('scan.proxy')}
							onReset={() => reset('scan.proxy')}
							disabled={readOnly}
							problem={proxyProblem}
						>
							{#snippet control(p)}
								<input
									class="wide mono"
									type="text"
									id={domId(p, 0)}
									placeholder="http://127.0.0.1:3128"
									autocomplete="off"
									spellcheck="false"
									readonly={readOnly}
									aria-invalid={proxyProblem ? 'true' : undefined}
									aria-describedby={proxyProblem ? domId(p, 2) : undefined}
									value={text(draft?.['scan.proxy'] ?? null)}
									oninput={(e) => set('scan.proxy', e.currentTarget.value)}
								/>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="NSFW sites"
							help="Include adult sites in scans. Off by default."
							labelled="by"
							changed={changed('scan.nsfw')}
							resettable={away('scan.nsfw')}
							resetText={resetText('scan.nsfw')}
							defaultText={label('scan.nsfw')}
							onReset={() => reset('scan.nsfw')}
							disabled={readOnly}
						>
							{#snippet control()}
								<Switch
									checked={draft?.['scan.nsfw'] === true}
									label="NSFW sites"
									hideLabel
									disabled={readOnly}
									onChange={(v) => set('scan.nsfw', v)}
								/>
							{/snippet}
						</SettingsRow>
					</div>
				{:else if group === 'ai'}
					<div class="runs-on">
						{#if app.status?.ai.is_cloud && app.status.ai.provider}
							<Callout
								tone="caution"
								title={`AI runs on ${providerLabel(app.status.ai.provider)}, a cloud provider`}
								text={consentSentence(app.status.ai.provider, app.status.ai.base_url ?? '')}
							/>
						{/if}
						<div class="runs-on-actions">
							<button type="button" disabled={readOnly} onclick={() => void goto(to('/settings/model'))}>Model on this PC…</button>
							<button type="button" disabled={readOnly} onclick={() => void goto(to('/settings/cloud'))}>Cloud provider…</button>
						</div>
					</div>
					{#if envBase}
						<Callout
							title="One setting comes from your environment"
							text="The endpoint below is set by LLAMA_SERVER_BASE_URL. It wins over the saved value, so it is shown here and cannot be edited."
						/>
					{/if}
					<div class="rows">
						<SettingsRow
							label="Model"
							help="The model that reads found profiles. Choose it in Set up."
							labelled="by"
							changed={changed('ai.model')}
							resettable={away('ai.model')}
							resetText={resetText('ai.model')}
							defaultText={label('ai.model')}
							onReset={() => reset('ai.model')}
							disabled={readOnly}
						>
							{#snippet control()}
								<div class="vbox">
									<span class="path">{valueLabel('ai.model', draft?.['ai.model'] ?? null)}</span>
									<button type="button" disabled={readOnly} onclick={() => void goto(to('/settings/model'))}>Set up</button>
								</div>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Endpoint"
							help={envBase
								? 'Set by the LLAMA_SERVER_BASE_URL environment variable. Unset it to edit the address here.'
								: 'Where the model server listens on this PC.'}
							changed={changed('ai.base_url')}
							resettable={!envBase && away('ai.base_url')}
							resetText={resetText('ai.base_url')}
							defaultText={label('ai.base_url')}
							onReset={() => reset('ai.base_url')}
							disabled={readOnly}
							envVar={envBase ? 'LLAMA_SERVER_BASE_URL' : undefined}
							problem={endpointProblem}
						>
							{#snippet control(p)}
								<input
									class="wide mono"
									type="text"
									id={domId(p, 0)}
									spellcheck="false"
									autocomplete="off"
									readonly={readOnly || !!envBase}
									aria-invalid={endpointProblem ? 'true' : undefined}
									aria-describedby={endpointProblem ? domId(p, 2) : undefined}
									value={envBase ?? text(draft?.['ai.base_url'] ?? null)}
									oninput={(e) => set('ai.base_url', e.currentTarget.value)}
								/>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Models folder"
							help="Where your .gguf model files live."
							labelled="by"
							changed={changed('ai.models_dir')}
							resettable={away('ai.models_dir')}
							resetText={resetText('ai.models_dir')}
							defaultText={label('ai.models_dir')}
							onReset={() => reset('ai.models_dir')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<div class="vbox">
									<span class="path">{valueLabel('ai.models_dir', draft?.['ai.models_dir'] ?? null)}</span>
									<button
										type="button"
										disabled={readOnly || !canPick}
										aria-describedby={canPick ? undefined : domId(p, 3)}
										onclick={browseModels}><Icon name="folder" />Browse</button
									>
									{#if !canPick}<span class="reason" id={domId(p, 3)}>Browse needs the new engine.</span>{/if}
								</div>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Temperature"
							help="Lower is steadier, higher varies more. 0.1 suits extraction."
							changed={changed('ai.temperature')}
							resettable={away('ai.temperature')}
							resetText={resetText('ai.temperature')}
							defaultText={label('ai.temperature')}
							onReset={() => reset('ai.temperature')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<div class="rng">
									<input
										type="range"
										id={domId(p, 0)}
										min="0"
										max="1"
										step="0.1"
										disabled={readOnly}
										value={num(draft?.['ai.temperature'] ?? 0.1)}
										oninput={(e) => set('ai.temperature', Math.round(Number(e.currentTarget.value) * 10) / 10)}
									/>
									<output for={domId(p, 0)} class="num">{valueLabel('ai.temperature', draft?.['ai.temperature'] ?? 0.1)}</output>
								</div>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Context length"
							help="How much page text the model can read at once, in tokens."
							changed={changed('ai.context_length')}
							resettable={away('ai.context_length')}
							resetText={resetText('ai.context_length')}
							defaultText={label('ai.context_length')}
							onReset={() => reset('ai.context_length')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<select
									class="compact"
									id={domId(p, 0)}
									disabled={readOnly}
									value={num(draft?.['ai.context_length'] ?? null)}
									onchange={(e) => set('ai.context_length', Number(e.currentTarget.value))}
								>
									{#each view?.choices.context_length ?? [] as n (n)}<option value={n}>{n}</option>{/each}
								</select>
							{/snippet}
						</SettingsRow>
					</div>
				{:else if group === 'appearance'}
					<div class="rows">
						<SettingsRow
							label="Theme"
							help="Choosing a card previews the whole app. Save keeps it; leaving without saving restores the saved one."
							labelled="by"
							wide
							changed={changed('output.theme')}
							resettable={away('output.theme')}
							resetText={resetText('output.theme')}
							defaultText={label('output.theme')}
							onReset={() => reset('output.theme')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<ThemeGallery
									saved={savedTheme}
									preview={previewTheme}
									labelPrefix={p}
									disabled={readOnly}
									onChoose={(name) => set('output.theme', name)}
								/>
							{/snippet}
							{#snippet extra()}
								{#if previewTheme !== savedTheme}<Tag variant="caution"><Icon name="eye" />Previewing {previewTheme}, not saved</Tag>{/if}
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Density"
							help="How tall table rows are."
							labelled="by"
							changed={changed('output.density')}
							resettable={away('output.density')}
							resetText={resetText('output.density')}
							defaultText={label('output.density')}
							onReset={() => reset('output.density')}
							disabled={readOnly}
						>
							{#snippet control(p)}
								<div class="seg" role="group" aria-labelledby={domId(p, 1)}>
									<button
										type="button"
										aria-pressed={draft?.['output.density'] !== 'compact'}
										disabled={readOnly}
										onclick={() => set('output.density', 'comfortable')}>Comfortable</button
									>
									<button
										type="button"
										aria-pressed={draft?.['output.density'] === 'compact'}
										disabled={readOnly}
										onclick={() => set('output.density', 'compact')}>Compact</button
									>
								</div>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Show diagnostics by default"
							help="Show the technical detail on a scan without asking each time."
							labelled="by"
							changed={changed('output.verbose')}
							resettable={away('output.verbose')}
							resetText={resetText('output.verbose')}
							defaultText={label('output.verbose')}
							onReset={() => reset('output.verbose')}
							disabled={readOnly}
						>
							{#snippet control()}
								<Switch
									checked={draft?.['output.verbose'] === true}
									label="Show diagnostics by default"
									hideLabel
									disabled={readOnly}
									onChange={(v) => set('output.verbose', v)}
								/>
							{/snippet}
						</SettingsRow>
					</div>
				{:else if group === 'browser'}
					<div class="rows">
						<SettingsRow label="Stealth browser" help="Runs pages the way a person's browser does, for accurate scans." labelled="by">
							{#snippet control()}
								<div class="vbox">
									<span class="status" class:ok={browserState === 'installed' || browserState === 'override'}>{browserWord}</span>
									{#if app.status?.browser?.version}<span class="meta mono">v{app.status.browser.version}</span>{/if}
									<button type="button" onclick={() => void goto(to('/settings/browser'))}>Manage</button>
								</div>
							{/snippet}
						</SettingsRow>
					</div>
					{#if !browserState}<p class="reason">This version cannot check for the browser yet. {ENGINE_REASON}</p>{/if}
				{:else if group === 'calibration'}
					<div class="rows">
						<SettingsRow label="Calibration" help="Which sites need the browser, so Auto knows where to use it." labelled="by">
							{#snippet control()}
								<div class="vbox">
									{#if calibrationError}
										<span class="meta">Cannot read the calibrations.</span>
									{:else if !calibrations || !calCounts}
										<span class="meta">Loading…</span>
									{:else if calibrations.length === 0}
										<span class="meta">Never calibrated</span>
									{:else}
										<span class="meta mono">{calCounts.http} http · {calCounts.browser} browser · {calCounts.unverified} unverified</span>
									{/if}
									<button type="button" onclick={() => void goto(to('/settings/calibration'))}>Open</button>
								</div>
							{/snippet}
						</SettingsRow>
					</div>
				{:else if group === 'data'}
					<div class="rows">
						<SettingsRow label="Database" help="Where every result is stored. It stays on this PC." labelled="by">
							{#snippet control()}
								<div class="vbox">
									<span class="path">{app.status?.paths.database ?? 'unknown'}</span>
									<button type="button" onclick={() => reveal('database')}><Icon name="folder" />Reveal</button>
								</div>
							{/snippet}
						</SettingsRow>
						<SettingsRow label="Settings file" help="Where these settings are saved." labelled="by">
							{#snippet control()}
								<div class="vbox">
									<span class="path">{view?.path ?? 'unknown'}</span>
									<button type="button" onclick={() => reveal('config')}><Icon name="folder" />Reveal</button>
								</div>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Check for updates on startup"
							help="Look for a new version each time the app opens. Off by default."
							labelled="by"
							changed={changed('update.check_on_startup')}
							resettable={away('update.check_on_startup')}
							resetText={resetText('update.check_on_startup')}
							defaultText={label('update.check_on_startup')}
							onReset={() => reset('update.check_on_startup')}
							disabled={readOnly}
						>
							{#snippet control()}
								<Switch
									checked={draft?.['update.check_on_startup'] === true}
									label="Check for updates on startup"
									hideLabel
									disabled={readOnly}
									onChange={(v) => set('update.check_on_startup', v)}
								/>
							{/snippet}
						</SettingsRow>
						<SettingsRow label="App version" help={`sift-osint ${app.status?.app_version ?? ''}`.trim()} labelled="by">
							{#snippet control(p)}
								<div class="vbox">
									<button
										type="button"
										disabled={!canUpdate || checking}
										aria-describedby={canUpdate ? undefined : domId(p, 3)}
										onclick={checkNow}><Icon name="download" />Check for updates</button
									>
									{#if !canUpdate}<span class="reason" id={domId(p, 3)}>{ENGINE_REASON}</span>{/if}
								</div>
							{/snippet}
						</SettingsRow>
					</div>
				{/if}

				{#if count > 0}
					<SaveBar
						{count}
						{saving}
						{blocked}
						note={null}
						onRevert={revert}
						onSave={() => void save()}
					/>
				{/if}
			{/if}
		</div>
	</div>
</section>

<Dialog open={pendingLeave !== null} title="Unsaved changes" onClose={() => (pendingLeave = null)} initialFocus=".stay">
	<p>{leaveText}</p>
	{#snippet actions()}
		<button type="button" class="danger" onclick={discardAndLeave}>Discard and leave</button>
		<button type="button" class="primary stay" onclick={() => (pendingLeave = null)}>Keep editing</button>
	{/snippet}
</Dialog>

<UpdateDialog
	open={update !== null}
	check={update}
	scanning={app.status?.active_job?.kind === 'scan'}
	onNotes={update?.notes_url ? () => void openExternal(update?.notes_url ?? '').catch(() => {}) : undefined}
	onUpdate={() => toasts.show('info', `Installing updates: ${ENGINE_REASON}`)}
	onClose={() => (update = null)}
/>

<style>
	.screen {
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
		max-width: 72rem;
	}
	.page-h {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.set {
		display: grid;
		grid-template-columns: 12.5rem minmax(0, 1fr);
		gap: var(--s-6);
		align-items: start;
	}
	.runs-on {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		margin-bottom: var(--s-4);
	}
	.runs-on-actions {
		display: flex;
		gap: var(--s-2);
		flex-wrap: wrap;
	}
	.set-main {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.set-main:focus {
		outline: none;
	}
	.rows {
		display: flex;
		flex-direction: column;
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.reason {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.path {
		flex: 1;
		min-width: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-1);
		overflow-wrap: anywhere;
	}
	.vbox {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
		width: 100%;
		min-height: 2rem;
	}
	.status {
		font-weight: 500;
		color: var(--ink-2);
	}
	.status.ok {
		color: var(--st-found);
	}
	select.compact {
		flex: 0 0 8.5rem;
		width: 8.5rem;
	}
	input.wide {
		flex: 1 1 auto;
		width: 100%;
		font-family: var(--font-mono);
		font-size: var(--t-meta);
	}
	input[readonly] {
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
	.seg {
		display: inline-flex;
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
		overflow: hidden;
	}
	.seg button {
		border: 0;
		border-left: 1px solid var(--line-strong);
		border-radius: 0;
		background: var(--bg);
		color: var(--ink-2);
	}
	.seg button:first-child {
		border-left: 0;
	}
	.seg button[aria-pressed='true'] {
		background: var(--tint-accent);
		color: var(--ink-1);
		box-shadow: inset 0 -2px 0 var(--primary);
	}
	@media (max-width: 1100px) {
		.set {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--s-4);
		}
	}
</style>
