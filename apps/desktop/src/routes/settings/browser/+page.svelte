<!--
	Settings → Stealth browser (TAURI_UI_DESIGN.md 7.5, plan 3.6). One card,
	its state from app_status.browser, then from the install events.

	Consent is per download: each attempt uses up the notice it was given
	(the engine refuses a second try with it), so after every attempt a new
	notice is fetched and the license box is drawn afresh, unticked. Nothing
	is remembered across sessions. A window that reloads mid-download
	re-attaches to the running job and carries on showing its progress.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import {
		attachInstall,
		browserLicenseNotice,
		cancelJob,
		dataSource,
		installBrowser,
		openExternal,
		removeBrowser,
		revealPath,
		toAppError
	} from '#lib/api/client.ts';
	import type { InstallEvent, LicenseNotice } from '#lib/api/types.ts';
	import Callout from '#lib/components/ui/Callout.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import SubPage from '#lib/components/settings/SubPage.svelte';
	import BrowserCard from '#lib/components/settings/BrowserCard.svelte';
	import { toasts } from '#lib/components/toasts.svelte.ts';
	import {
		BROWSER_SIZE_BYTES,
		ENGINE_REASON,
		FAST_MODE_ALONE,
		browserViewFrom,
		bytesLabel,
		initialInstall,
		installStep,
		type InstallState
	} from '#lib/settings.ts';

	const canInstall = dataSource('install_browser') === 'engine';
	const realNotice = dataSource('browser_license_notice') === 'engine';
	const canManage = dataSource('remove_browser') === 'engine';
	const canReveal = dataSource('reveal_path') === 'engine';

	let notice = $state<LicenseNotice | null>(null);
	let install = $state<InstallState>(initialInstall(browserViewFrom(app.status?.browser?.state)));
	let attempt = $state(0);
	let confirmRemove = $state(false);
	let removing = $state(false);
	/** True while this window's own install call is in flight. */
	let inFlight = false;
	const busy = $derived(install.view === 'downloading' || install.view === 'verifying');

	// A status refresh (Check again, the end of a job) resets the card unless a
	// download is running or its outcome is still on screen.
	$effect(() => {
		const view = browserViewFrom(app.status?.browser?.state);
		untrack(() => {
			const showing = install.view === 'cancelled' || install.view === 'verification_failed' || install.error !== null;
			if (!busy && !(showing && view === 'not_installed')) install = initialInstall(view);
		});
	});

	function fetchNotice() {
		if (!realNotice) return;
		notice = null;
		browserLicenseNotice()
			.then((n) => (notice = n))
			.catch(() => (notice = null));
	}

	// A fresh notice for every attempt; the first one on arrival.
	$effect(() => {
		void attempt;
		untrack(fetchNotice);
	});

	// A window that reloaded mid-download picks the job up again.
	$effect(() => {
		const job = app.status?.active_job;
		if (!job || job.kind !== 'browser_install') return;
		untrack(() => {
			if (busy || inFlight) return;
			install = { ...initialInstall('downloading'), jobId: job.job_id };
			attachInstall(job.job_id, onEvent).catch(() => void app.refreshStatus());
		});
	});

	const sizeText = $derived(bytesLabel(notice?.size_bytes ?? BROWSER_SIZE_BYTES));

	function onEvent(event: InstallEvent) {
		install = installStep(install, event);
		if (event.type === 'finished') void app.refreshStatus();
	}

	async function download() {
		if (!canInstall || !notice || inFlight) return;
		inFlight = true;
		let finished = false;
		const listen = (event: InstallEvent) => {
			if (event.type === 'finished') finished = true;
			onEvent(event);
		};
		try {
			const final = await installBrowser(notice.notice_id, listen);
			if (!finished) install = initialInstall(browserViewFrom(final.state));
		} catch (error) {
			// A refusal before the job started (busy, no consent) sends no
			// `finished` event; show it the same way.
			const e = toAppError(error);
			if (!finished) install = installStep(install, { type: 'finished', outcome: e.code === 'cancelled' ? 'cancelled' : 'failed', error: e });
		} finally {
			inFlight = false;
			attempt += 1;
			void app.refreshStatus();
		}
	}

	async function cancel() {
		if (install.jobId) await cancelJob(install.jobId).catch(() => {});
	}

	async function remove() {
		removing = true;
		try {
			const state = await removeBrowser();
			install = initialInstall(browserViewFrom(state.state));
			toasts.show('success', 'Browser removed. Scans use fast mode until you download it again.');
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		} finally {
			removing = false;
			confirmRemove = false;
			void app.refreshStatus();
		}
	}

	async function reveal() {
		try {
			await revealPath('browser');
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}

	async function readLicense() {
		if (!notice) return;
		try {
			await openExternal(notice.license_url);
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

	const jobRunning = $derived(app.status?.active_job && app.status.active_job.kind !== 'browser_install' ? app.status.active_job : null);
	const manageReason = $derived(
		!canManage ? ENGINE_REASON : jobRunning ? 'A scan or profile build is running. Remove the browser after it finishes.' : null
	);
	const engineReason = $derived(
		!canInstall
			? `Downloading: ${ENGINE_REASON}`
			: jobRunning
				? 'A scan or profile build is running. Download after it finishes.'
				: notice
					? null
					: 'Loading the license notice…'
	);
</script>

<SubPage group="browser" title="Stealth browser">
	<BrowserCard
		state={install}
		{attempt}
		{sizeText}
		version={app.status?.browser?.version}
		path={app.status?.browser?.path ?? app.status?.paths.browser_cache}
		platform={notice?.platform}
		{engineReason}
		licenseReason={realNotice ? null : 'The license link arrives with the new engine.'}
		onReadLicense={realNotice && notice ? readLicense : undefined}
		{manageReason}
		onDownload={() => void download()}
		onCancel={() => void cancel()}
		onCheckAgain={() => void app.refreshStatus()}
		onFastMode={() => void goto(to('/scan'))}
		onReveal={() => (canReveal ? void reveal() : toasts.show('info', `Showing the browser folder: ${ENGINE_REASON}`))}
		onRemove={() => (confirmRemove = true)}
		onCopyDetails={(text) => void copy(text)}
	/>
	{#if install.view === 'not_installed' || install.view === 'unknown' || install.view === 'cancelled'}
		<div class="below">
			<Callout tone="caution" title="Without the browser" text={FAST_MODE_ALONE}>
				<span class="mark">Results fetched this way are marked <Tag variant="caution" text="fast check" /></span>
			</Callout>
		</div>
	{/if}
</SubPage>

<Dialog open={confirmRemove} title="Remove the stealth browser?" onClose={() => (confirmRemove = false)} initialFocus="[data-initial]">
	<p class="ink2">
		This deletes the downloaded browser{#if app.status?.browser?.version}&nbsp;(version {app.status.browser.version}){/if}. The Python install
		uses the same copy, so it loses it too. Your results are not touched.
	</p>
	<p class="ink2">Scans use fast mode until you download it again.</p>
	{#snippet actions()}
		<button type="button" class="ghost" data-initial="" onclick={() => (confirmRemove = false)}>Keep it</button>
		<button type="button" class="danger" disabled={removing} onclick={() => void remove()}><Icon name="trash" />Remove the browser</button>
	{/snippet}
</Dialog>

<style>
	.below {
		max-width: 46rem;
	}
	.mark {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
	}
	.ink2 {
		margin: 0 0 var(--s-3);
		color: var(--ink-2);
	}
</style>
