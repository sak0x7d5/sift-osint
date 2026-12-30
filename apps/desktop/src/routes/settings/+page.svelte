<!--
	Settings (TAURI_UI_DESIGN.md 7.4, TAURI_UI_PLAN.md 3.4). Real tabs, one
	group at a time, the group in the URL (?group=). One draft for every
	group, so switching tabs never drops an edit; the shared save bar counts
	the changes. Theme and density preview live; leaving with changes asks
	first and, if discarded, puts the saved theme and density back (carried).
	Every group opens here, in the one panel; none has a page of its own.
	A save that would send page text to a new recipient asks for consent first.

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
		dataSource,
		aiSetupClose,
		cloudState,
		getSettings,
		grantCloudConsent,
		revealPath,
		saveSettings,
		toAppError
	} from '#lib/api/client.ts';
	import type { AppError, RevealTarget, SettingsPatch, SettingsView, TransportChoice } from '#lib/api/types.ts';
	import { applyTheme, resolveTheme, type ThemeName } from '#lib/themes/index.ts';
	import { hasModKey } from '#lib/platform.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import {
		DEFAULT_DENSITY,
		ENGINE_REASON,
		GROUPS,
		LOCAL_PROVIDER,
		changeCount,
		changedKeys,
		dirtyGroups,
		draftFrom,
		parseGroup,
		patchFor,
		resetLabel,
		resolveDensity,
		sameValue,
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
	import AiPanel from '#lib/components/settings/AiPanel.svelte';
	import BrowserPanel from '#lib/components/settings/BrowserPanel.svelte';
	import CalibrationPanel from '#lib/components/settings/CalibrationPanel.svelte';
	import CloudConsentDialog from '#lib/components/settings/CloudConsentDialog.svelte';
	import { updates } from '#lib/updates.svelte.ts';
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
	const count = $derived(changeCount(changes));
	const dirty = $derived(dirtyGroups(changes));

	const proxyProblem = $derived(draft ? urlProblem(draft['scan.proxy'], { optional: true }) : null);
	const cloud = $derived(draft !== null && draft['ai.provider'] !== LOCAL_PROVIDER);
	// The environment's address only ever replaces the one of a model on this PC.
	const endpointProblem = $derived(draft && (cloud || !envBase) ? urlProblem(draft['ai.base_url'], { optional: false }) : null);
	const aiChanged = $derived(dirty.has('ai'));
	let aiMissing = $state<string | null>(null);
	const blocked = $derived.by(() => {
		if (proxyProblem) return 'Fix the proxy address first.';
		if (!aiChanged) return null;
		if (endpointProblem) return draft?.['ai.base_url'] ? 'Fix the server address first.' : 'Add the server address first.';
		return aiMissing ?? (String(draft?.['ai.model'] ?? '').trim() === '' ? 'Choose a model first.' : null);
	});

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

	function setAll(values: Partial<Draft>) {
		if (draft && !readOnly) draft = { ...draft, ...values };
	}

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
		saving = true;
		try {
			if (aiChanged && cloud) {
				const access = await cloudState(provider, address);
				if (!access.consented) {
					consentOpen = true;
					return;
				}
			}
			await write(patchFor(draft, saved));
		} catch (error) {
			failed(error);
		} finally {
			saving = false;
		}
	}

	async function write(patch: SettingsPatch) {
		const ai = aiChanged;
		const next = await saveSettings(patch);
		app.setSettings(next);
		if (ai) {
			// The status strip and the dock say which model is used, and where.
			await app.refreshStatus();
			// Finding models may have started a llama-server; a scan starts its own.
			if (dataSource('ai_setup_close') === 'engine') await aiSetupClose().catch(() => {});
		}
		toasts.show('success', mode === 'engine' ? `Saved to ${next.path}` : 'Saved to the sample settings. They reset when the page reloads.');
	}

	function failed(error: unknown) {
		const e = toAppError(error);
		toasts.show('error', `Cannot save: ${e.message}`, e.detail);
	}

	// ---- agreeing to send page text (per provider and address)

	const provider = $derived(String(draft?.['ai.provider'] ?? LOCAL_PROVIDER));
	const address = $derived(String(draft?.['ai.base_url'] ?? '').trim());
	let consentOpen = $state(false);
	let consentTick = $state(0);

	async function agree() {
		if (!draft || !saved || saving) return;
		saving = true;
		try {
			await grantCloudConsent(provider, address);
			consentOpen = false;
			consentTick += 1;
			if (count > 0) await write(patchFor(draft, saved));
			else toasts.show('success', 'Agreed. The AI can be used again.');
		} catch (error) {
			failed(error);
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

	// ---- data and updates

	async function reveal(which: RevealTarget) {
		try {
			await revealPath(which);
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}

	const canUpdate = $derived(updates.supported);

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
		<SettingsNav current={group} onSelect={selectGroup} {dirty} tabPrefix={tabs} panelPrefix={panel} />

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
							<button type="button" disabled={!canUpdate || updates.checking} aria-describedby={canUpdate ? undefined : domId(reasons, 0)} onclick={() => void updates.checkNow()}
								><Icon name="download" />Check for updates</button
							>
						{/snippet}
						{#if !canUpdate}<span class="reason" id={domId(reasons, 0)}>Checking for updates needs the desktop app.</span>{/if}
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
							label="Fetching"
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
									onCalibration={() => selectGroup('calibration')}
								/>
							{/snippet}
						</SettingsRow>
						<SettingsRow
							label="Sites at a time"
							help="Higher is faster and more likely to be rate-limited."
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
							help="Send site requests through this proxy. Leave empty for none."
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
				{:else if group === 'ai'}
					<AiPanel
						{draft}
						saved={saved ?? draft}
						{defaults}
						{readOnly}
						{envBase}
						addressProblem={endpointProblem}
						{consentTick}
						bind:missing={aiMissing}
						onSet={setAll}
						onAgree={() => (consentOpen = true)}
					/>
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
					</div>
				{:else if group === 'browser'}
					<BrowserPanel />
				{:else if group === 'calibration'}
					<CalibrationPanel />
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
							help="Ask GitHub for a new version when the app opens, at most every six hours. Off by default."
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
										disabled={!canUpdate || updates.checking}
										aria-describedby={canUpdate ? undefined : domId(p, 3)}
										onclick={() => void updates.checkNow()}><Icon name="download" />Check for updates</button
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

<CloudConsentDialog open={consentOpen} {provider} baseUrl={address} busy={saving} onAccept={() => void agree()} onCancel={() => (consentOpen = false)} />

<Dialog open={pendingLeave !== null} title="Unsaved changes" onClose={() => (pendingLeave = null)} initialFocus=".stay">
	<p>{leaveText}</p>
	{#snippet actions()}
		<button type="button" class="danger" onclick={discardAndLeave}>Discard and leave</button>
		<button type="button" class="primary stay" onclick={() => (pendingLeave = null)}>Keep editing</button>
	{/snippet}
</Dialog>

<style>
	.screen {
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
		max-width: 72rem;
	}
	.page-h {
		/* As tall as its tallest tag, so the page does not move when it changes. */
		min-height: 1.75rem;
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
