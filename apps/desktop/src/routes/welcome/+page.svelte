<!--
	First run (TAURI_UI_DESIGN.md 7.9, plan 3.1). Full window, no rail: the
	layout renders this route without the rail and OPSEC strip. Three steps, each
	skippable: how pages are fetched · AI · ready. Ready shows how sift works in
	three steps (HowItWorks) and lands on Scan with the cursor in the username
	box, or on Model setup when a model was asked for.

	Nothing downloads until the license box is ticked. Each attempt uses up its
	license notice, so afterwards a new one is fetched and the box is drawn
	afresh, unticked (plan 3.6). A browser already in the cache (shared with
	the Python install) shows as installed and downloads nothing.
	"Use fast mode for now" saves scan.transport = http to the config file;
	"Decide later" and "Skip setup" keep Auto.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import { browserLicenseNotice, cancelJob, dataSource, installBrowser, openExternal, saveSettings, toAppError } from '#lib/api/client.ts';
	import type { InstallEvent, LicenseNotice } from '#lib/api/types.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import BrandMark from '#lib/components/shell/BrandMark.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import HowItWorks from '#lib/components/HowItWorks.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import ConsentBox from '#lib/components/settings/ConsentBox.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import {
		BROWSER_SIZE_BYTES,
		ENGINE_REASON,
		browserViewFrom,
		bytesLabel,
		initialInstall,
		installStep,
		progressLabel,
		transportFor,
		welcomeSummary,
		type AiChoice,
		type FetchChoice,
		type InstallState
	} from '#lib/settings.ts';

	type StepId = 'fetch' | 'ai' | 'ready';
	let step = $state<StepId>('fetch');
	let fetching = $state<FetchChoice>('later');
	let aiChoice = $state<AiChoice>('none');

	const canInstall = dataSource('install_browser') === 'engine';
	const realNotice = dataSource('browser_license_notice') === 'engine';
	const aiReady = $derived(app.status?.capabilities.ai === true);
	let notice = $state<LicenseNotice | null>(null);
	let install = $state<InstallState>(initialInstall(browserViewFrom(app.status?.browser?.state ?? 'not_installed')));
	let attempt = $state(0);
	let inFlight = false;
	const present = $derived(install.view === 'installed' || install.view === 'override');

	// A fresh notice for every attempt; the first one on arrival.
	$effect(() => {
		void attempt;
		if (!realNotice) return;
		notice = null;
		browserLicenseNotice()
			.then((n) => (notice = n))
			.catch(() => (notice = null));
	});
	const sizeText = $derived(bytesLabel(notice?.size_bytes ?? BROWSER_SIZE_BYTES));
	const progress = $derived(progressLabel(install.downloaded, install.total));

	// ---- steps

	let heading = $state<HTMLHeadingElement | undefined>();
	async function go(next: StepId) {
		step = next;
		await tick();
		heading?.focus();
	}

	async function download() {
		if (!canInstall || !notice || inFlight) return;
		inFlight = true;
		let finished = false;
		const listen = (event: InstallEvent) => {
			if (event.type === 'finished') finished = true;
			install = installStep(install, event);
		};
		try {
			const final = await installBrowser(notice.notice_id, listen);
			if (!finished) install = initialInstall(browserViewFrom(final.state));
			if (install.view === 'installed') {
				fetching = 'browser';
				void go('ai');
			}
		} catch (error) {
			// A refusal before the job started (busy, no consent) sends no `finished` event.
			const e = toAppError(error);
			if (!finished) install = installStep(install, { type: 'finished', outcome: e.code === 'cancelled' ? 'cancelled' : 'failed', error: e });
		} finally {
			inFlight = false;
			attempt += 1;
			void app.refreshStatus();
		}
	}

	async function readLicense() {
		if (!notice) return;
		await openExternal(notice.license_url).catch((error) => {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		});
	}

	function choose(choice: FetchChoice) {
		fetching = choice;
		void go('ai');
	}

	/** Store the transport choice: in the file when the engine can, else for this session. */
	async function keepTransport(): Promise<void> {
		const view = app.settings;
		const transport = transportFor(fetching);
		if (!view || view.values.scan.transport === transport || view.state === 'newer_version') return;
		const patch = { 'scan.transport': transport };
		try {
			app.setSettings(await saveSettings(patch));
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', `Cannot save the choice: ${e.message}`, e.detail);
		}
	}

	async function startScanning() {
		await keepTransport();
		await goto(to('/scan'));
		await tick();
		const box =
			document.querySelector<HTMLInputElement>('#scan-username') ??
			document.querySelector<HTMLInputElement>('main input[type="text"], main input[type="search"]');
		box?.focus();
	}

	async function setUpModel() {
		await keepTransport();
		await goto(to('/settings?group=ai'));
	}

	const summary = $derived(welcomeSummary(fetching, aiChoice));
	const STEPS: { id: StepId; label: string }[] = [
		{ id: 'fetch', label: 'Fetching' },
		{ id: 'ai', label: 'AI' },
		{ id: 'ready', label: 'Ready' }
	];
	const order = $derived(STEPS.findIndex((s) => s.id === step));
</script>

<div class="welcome grid-canvas">
	<div class="wel-main">
		<div class="wel-top">
			<span class="brand"><BrandMark /><span>sift</span></span>
			<span class="meta mono">/ FIRST RUN</span>
			<span class="spacer"></span>
			<ol class="wsteps" aria-label="Setup steps">
				{#each STEPS as s, i (s.id)}
					<li class:done={i < order} class:cur={i === order} aria-current={i === order ? 'step' : undefined}>
						<span class="n">{String(i + 1).padStart(2, '0')}</span><span>{s.label}</span>
						{#if i < order}<Icon name="check" /><span class="visually-hidden">(done)</span>{/if}
					</li>
				{/each}
			</ol>
			<span class="spacer"></span>
			<button type="button" class="ghost sm skip" onclick={() => void goto(to('/library'))}>Skip setup</button>
		</div>

		{#if step === 'fetch'}
			<div class="wel-h">
				<h1 bind:this={heading} tabindex="-1">How should pages be fetched?</h1>
				<p>The app is useful before anything downloads. You can change this any time in Settings.</p>
			</div>
			<div class="wgrid">
				<div class="card wcard tick">
					<div class="hd">
						<span class="ic"><Icon name="globe" /></span><strong>Stealth browser</strong><span class="spacer"></span>
						{#if install.view === 'verification_failed'}<Tag variant="danger" text="verification failed" />{:else}<Tag variant="ok" text="accurate" />{/if}
					</div>
					{#if install.view === 'downloading' || install.view === 'verifying'}
						<div class="stack">
							<strong class="num">{install.view === 'verifying' ? 'Checking the download' : progress.text}</strong>
							<div class="progress" role="progressbar" aria-label="Download progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow={progress.percent ?? undefined}>
								<svg viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true"
									><rect class="track" x="0" y="0" width="100" height="4" /><rect class="fill" x="0" y="0" width={progress.percent ?? 0} height="4" /></svg
								>
							</div>
							<p class="meta">Downloading from CloakHQ. The file is checked against its signature before it is installed.</p>
						</div>
						{#if install.view === 'downloading'}
							<div class="row"><button type="button" onclick={() => install.jobId && void cancelJob(install.jobId).catch(() => {})}><Icon name="x" />Cancel</button></div>
						{/if}
					{:else if install.view === 'verification_failed'}
						<Callout
							tone="danger"
							alert
							title="Verification failed: possible tampering"
							text="The download did not match its signature. It was deleted and will not be retried from another source."
						/>
						<p class="ink2">Nothing was installed. You can carry on in fast mode, or decide later.</p>
						{#if install.error?.detail}
							<details class="det"><summary><Icon name="chevron-right" />Details</summary><pre class="raw wrap-anywhere">{install.error.detail}</pre></details>
						{/if}
					{:else if install.view === 'unsupported' || install.view === 'override_missing'}
						<p class="ink2" role="status">
							{install.view === 'unsupported'
								? 'CloakHQ publishes no browser build for this platform, so there is nothing to download.'
								: 'CLOAKBROWSER_BINARY_PATH points to a file that does not exist. Fix or unset it, then restart sift.'}
							Fast mode works without it.
						</p>
					{:else if present}
						<p class="ink2" role="status">
							{install.view === 'override' ? 'Using your own browser (CLOAKBROWSER_BINARY_PATH).' : 'Already installed'}{#if app.status?.browser?.version}&nbsp;· version {app.status.browser.version}{/if}. Nothing to download.
						</p>
						<div class="row"><button type="button" class="primary" onclick={() => choose('browser')}><Icon name="check" />Use the stealth browser</button></div>
					{:else}
						{#if install.view === 'cancelled'}<p role="status">Download cancelled. Nothing was installed.</p>{/if}
						{#if install.error && install.view === 'not_installed'}
							<Callout tone="danger" alert title="The browser was not installed" text={install.error.message} />
						{/if}
						<p class="ink2">Opens each page in a real browser, so sites that build their page with scripts, like Instagram, are read properly.</p>
						<dl class="facts-l">
							<dt>Size</dt>
							<dd>{sizeText}</dd>
							<dt>From</dt>
							<dd>CloakHQ, not this app</dd>
						</dl>
						{#key attempt}<ConsentBox
							summary="short"
							{sizeText}
							engineReason={canInstall ? (notice ? null : 'Loading the license notice…') : `Downloading: ${ENGINE_REASON}`}
							onReadLicense={realNotice && notice ? readLicense : undefined}
							licenseReason={realNotice ? null : 'The license link arrives with the new engine.'}
							onDownload={() => void download()}
						/>{/key}
					{/if}
				</div>
				<div class="card wcard">
					<div class="hd">
						<span class="ic"><Icon name="radar" /></span><strong>Fast mode</strong><span class="spacer"></span>
						<Tag variant="caution"><Icon name="alert-triangle" />can miss real accounts</Tag>
					</div>
					<p class="ink2">No download.</p>
					<p>
						Works right now. It doesn't wait for sites that build their page with scripts, like Instagram, so it can report a real account as not
						found. Results fetched this way are marked.
					</p>
					<p class="meta mark">The mark looks like this: <Tag variant="caution" text="fast check" /></p>
				</div>
			</div>
			<div class="wfoot">
				<button type="button" onclick={() => choose('fast')}>Use fast mode for now</button>
				<button type="button" class="ghost" onclick={() => choose('later')}>Decide later</button>
				<span class="meta">Deciding later keeps Auto; the first scan that needs the browser asks again.</span>
			</div>
			<p class="note" role="note"><span class="light"></span>Nothing is downloaded until you tick the license box. Scan results stay on this PC.</p>
		{:else if step === 'ai'}
			<h1 class="visually-hidden" bind:this={heading} tabindex="-1">AI analysis</h1>
			<div class="card wsingle">
				<div class="hd">
					<span class="ic"><Icon name="cpu" /></span><strong>AI analysis</strong>
					<Tag text={aiReady ? 'optional' : 'later version'} />
				</div>
				{#if aiReady}
					<p>It reads the pages a scan finds, checks which accounts are theirs, and lists the facts with their sources. Scans work without it.</p>
					<p class="meta">It can run on this PC, so nothing leaves it, or at a cloud provider, which receives the page text and cannot check accounts.</p>
					<div class="row">
						<button
							type="button"
							class="primary"
							onclick={() => {
								aiChoice = 'model';
								void go('ready');
							}}><Icon name="cpu" />Use a model</button
						>
						<button
							type="button"
							onclick={() => {
								aiChoice = 'none';
								void go('ready');
							}}>No AI for now</button
						>
					</div>
				{:else}
					<p><strong>AI arrives in a later version.</strong></p>
					<p class="ink2">
						When it does, it will run on a model on your own PC, and nothing will be sent anywhere else. Scans, the library and your saved results all
						work now.
					</p>
					<div class="row"><button type="button" class="primary" onclick={() => void go('ready')}>Continue</button></div>
				{/if}
			</div>
			<div class="wfoot"><button type="button" class="ghost" onclick={() => void go('fetch')}><Icon name="chevron-left" />Back</button></div>
		{:else}
			<div class="wel-h">
				<h1 bind:this={heading} tabindex="-1">How sift works</h1>
			</div>
			<div class="ready">
				<HowItWorks />
				<div class="card wsingle">
					<ul class="chosen">
						{#each summary as line (line.title)}
							<li>
								<span class="ok"><Icon name="check" /></span>
								<span>
									<strong>{line.title}</strong>
									<span class="d">{line.text}{#if line.noBrowserTag}&nbsp;<Tag variant="caution" text="fast check" />.{/if}</span>
								</span>
							</li>
						{/each}
					</ul>
					{#if aiChoice === 'model'}
						<div class="row">
							<button type="button" class="primary lg" onclick={() => void setUpModel()}><Icon name="cpu" />Set up the model</button>
							<button type="button" onclick={() => void startScanning()}>Scan first</button>
						</div>
					{:else}
						<div class="row"><button type="button" class="primary lg" onclick={() => void startScanning()}><Icon name="radar" />Scan a username</button></div>
					{/if}
					<p class="meta">Start with your own username: you can tell which results are right.</p>
				</div>
			</div>
			<div class="wfoot"><button type="button" class="ghost" onclick={() => void go('ai')}><Icon name="chevron-left" />Back</button></div>
		{/if}
	</div>
</div>

<style>
	.welcome {
		min-height: 100%;
		background-color: var(--bg);
	}
	.wel-main {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
		padding: var(--s-5);
		max-width: 66rem;
		width: 100%;
		margin: 0 auto;
	}
	.wel-top {
		display: flex;
		align-items: center;
		gap: var(--s-4);
		flex-wrap: wrap;
		padding-bottom: var(--s-3);
		border-bottom: 1px solid var(--line);
	}
	/* The rail's brand: the same mark and the same mono caps "SIFT". */
	.brand {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		font: 600 1rem / 1 var(--font-mono);
		letter-spacing: 0.18em;
		text-transform: uppercase;
		color: var(--ink-1);
	}
	.skip {
		font-family: var(--font-mono);
		text-transform: uppercase;
		letter-spacing: 0.08em;
	}
	.spacer {
		flex: 1;
	}
	.wsteps {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
		font: 500 0.75rem / 1 var(--font-mono);
		letter-spacing: 0.12em;
		text-transform: uppercase;
	}
	.wsteps li {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		color: var(--ink-2);
	}
	.wsteps li + li::before {
		content: '\2014';
		color: var(--line-strong);
		margin-right: var(--s-1);
	}
	.wsteps li :global(.icon) {
		color: var(--st-found);
	}
	.wsteps li.cur {
		color: var(--ink-1);
	}
	.wsteps li.cur .n {
		color: var(--primary);
	}
	.wel-h h1 {
		font: 600 var(--t-case) / 1.1 var(--font-cond);
	}
	.wel-h h1:focus,
	h1:focus {
		outline: none;
	}
	.wel-h p {
		color: var(--ink-2);
		margin: var(--s-2) 0 0;
		max-width: 60ch;
	}
	.wgrid {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--s-4);
		align-items: start;
	}
	.card {
		padding: var(--s-4) var(--s-5);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.wcard,
	.wsingle {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		min-width: 0;
	}
	.wsingle {
		max-width: 40rem;
		gap: var(--s-4);
	}
	.ready {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 22rem;
		gap: var(--s-6);
		align-items: start;
	}
	.hd {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
	}
	.hd strong {
		font-size: var(--t-title);
		font-weight: 600;
	}
	.ic {
		display: inline-flex;
		color: var(--primary);
	}
	p {
		margin: 0;
	}
	.ink2 {
		color: var(--ink-2);
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.mark {
		display: flex;
		align-items: center;
		gap: var(--s-2);
	}
	.facts-l {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--s-1) var(--s-4);
		margin: 0;
	}
	.facts-l dt {
		color: var(--ink-2);
	}
	.facts-l dd {
		margin: 0;
		min-width: 0;
	}
	.row,
	.wfoot {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.progress svg {
		display: block;
		width: 100%;
		height: 4px;
	}
	.progress .track {
		fill: var(--raise-2);
	}
	.progress .fill {
		fill: var(--primary);
	}
	.note {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding-top: var(--s-3);
		border-top: 1px solid var(--line);
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
	}
	.light {
		width: 0.45rem;
		height: 0.45rem;
		border-radius: 50%;
		background: var(--st-found);
	}
	.chosen {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.chosen li {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		gap: var(--s-3);
		align-items: start;
	}
	.chosen .ok {
		display: inline-flex;
		margin-top: 0.15rem;
		color: var(--st-found);
	}
	.chosen .d {
		display: block;
		color: var(--ink-2);
		font-size: var(--t-meta);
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
	@media (max-width: 760px) {
		.ready,
		.wgrid {
			grid-template-columns: minmax(0, 1fr);
		}
		.wel-main {
			padding: var(--s-4);
		}
	}
</style>
