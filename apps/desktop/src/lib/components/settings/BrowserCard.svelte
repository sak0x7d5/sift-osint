<!--
	The one card on Settings → Stealth browser (TAURI_UI_DESIGN.md 7.5, plan
	3.6). Its body changes with the state: not installed (or not checked, when
	this build cannot tell), downloading, cancelled, verifying, installed,
	override in use, override missing, unsupported platform, verification
	failed (possible tampering, never retried elsewhere) and blocked by
	Windows (what happened, Scan in fast mode, Details; no advice to turn
	protection off). Presentational: the route owns the state and the calls.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import Callout from '#lib/components/ui/Callout.svelte';
	import KvLine from '#lib/components/ui/KvLine.svelte';
	import ConsentBox from './ConsentBox.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { FAST_MODE_ALONE, progressLabel, type InstallState } from '#lib/settings.ts';

	type Props = {
		state: InstallState;
		/** Bumped after every download attempt: the license box is drawn
		 * afresh, so it is unticked again for the next one (plan 3.6). */
		attempt?: number;
		sizeText: string;
		version?: string;
		path?: string;
		platform?: string;
		/** Why Download cannot run even when ticked (null = it can). */
		engineReason?: string | null;
		/** Why Reveal / Remove cannot run (null = they can). */
		manageReason?: string | null;
		licenseReason?: string | null;
		onReadLicense?: () => void;
		onDownload: () => void;
		onCancel: () => void;
		onCheckAgain: () => void;
		onFastMode: () => void;
		onReveal: () => void;
		onRemove: () => void;
		onCopyDetails: (text: string) => void;
	};

	let {
		state,
		attempt = 0,
		sizeText,
		version,
		path,
		platform,
		engineReason = null,
		manageReason = null,
		licenseReason = null,
		onReadLicense,
		onDownload,
		onCancel,
		onCheckAgain,
		onFastMode,
		onReveal,
		onRemove,
		onCopyDetails
	}: Props = $props();

	const p = uniquePrefix('bcard');
	const progress = $derived(progressLabel(state.downloaded, state.total));
	const detailText = $derived(state.error?.detail ?? state.error?.message ?? '');
	const v = $derived(state.view);
	const consent = $derived(v === 'not_installed' || v === 'unknown' || v === 'cancelled');
</script>

<div class="card bcard tick">
	<div class="bhead">
		<span class="i"><Icon name="globe" size={20} /></span>
		<div class="name"><strong>CloakBrowser</strong><span class="meta">Stealth browser, from CloakHQ</span></div>
		<span class="spacer"></span>
		{#if v === 'downloading'}<Tag text="Downloading" />
		{:else if v === 'verifying'}<Tag text="Verifying" />
		{:else if v === 'installed'}<span class="st" data-kind="found"><Icon name="found" /><span>Installed</span></span>
		{:else if v === 'override'}<span class="st" data-kind="found"><Icon name="found" /><span>Using your own browser</span></span>
		{:else if v === 'override_missing'}<span class="st" data-kind="blocked"><Icon name="blocked" /><span>Override missing</span></span>
		{:else if v === 'unsupported'}<span class="st" data-kind="rejected"><Icon name="rejected" /><span>Unsupported platform</span></span>
		{:else if v === 'verification_failed'}<span class="st" data-kind="blocked"><Icon name="blocked" /><span>Verification failed</span></span>
		{:else if v === 'blocked'}<span class="st" data-kind="blocked"><Icon name="blocked" /><span>Blocked by Windows</span></span>
		{:else if v === 'unknown'}<span class="st" data-kind="inconclusive"><Icon name="inconclusive" /><span>Not checked</span></span>
		{:else}<span class="st" data-kind="absent"><Icon name="absent" /><span>Not installed</span></span>{/if}
	</div>

	{#if consent}
		{#if v === 'cancelled'}<p class="lead" role="status">Download cancelled. Nothing was installed.</p>{/if}
		{#if v === 'not_installed' && state.error}
			<Callout tone="danger" alert title="The browser was not installed" text={state.error.message} />
			{#if state.error.detail}
				<details class="det">
					<summary><Icon name="chevron-right" />Details</summary>
					<pre class="raw wrap-anywhere">{state.error.detail}</pre>
				</details>
			{/if}
		{/if}
		{#if v === 'unknown'}
			<p class="lead">This version cannot tell yet whether the browser is installed. If you scanned with the Python install, it may already be there.</p>
		{/if}
		<p class="lead">Accurate scans run each page in a real browser. Without it, scans use fast mode. Nothing is downloaded until you ask.</p>
		<KvLine
			label="Download"
			items={[
				{ key: 'Size', value: sizeText },
				{ key: 'Source', value: 'CloakHQ, not this app' },
				...(path ? [{ key: 'Saved to', value: path }] : []),
				{ key: 'Shared', value: 'with the Python install' }
			]}
		/>
		{#key attempt}
			<ConsentBox summary="full" {sizeText} {engineReason} {onReadLicense} {licenseReason} {onDownload} />
		{/key}
	{:else if v === 'downloading'}
		<div class="stack">
			<div class="row"><strong class="num">{progress.text}</strong></div>
			<div
				class="progress"
				role="progressbar"
				aria-label="Download progress"
				aria-valuemin="0"
				aria-valuemax="100"
				aria-valuenow={progress.percent ?? undefined}
			>
				<svg viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true"><rect class="track" x="0" y="0" width="100" height="4" /><rect
						class="fill"
						x="0"
						y="0"
						width={progress.percent ?? 0}
						height="4"
					/></svg
				>
			</div>
			<p class="meta">Downloading from CloakHQ. The file is checked against its signature before anything is installed.</p>
		</div>
		<div class="row"><button type="button" onclick={onCancel}><Icon name="x" />Cancel</button></div>
	{:else if v === 'verifying'}
		<div class="stack">
			<div class="row"><strong>Checking the download</strong><span class="meta">· {sizeText} downloaded</span></div>
			<p class="meta">Comparing the file with its signature. It is unpacked only if they match.</p>
		</div>
	{:else if v === 'installed'}
		<KvLine
			label="Installed browser"
			items={[
				{ key: 'Version', value: version ?? 'unknown' },
				{ key: 'Path', value: path ?? 'unknown' },
				{ key: 'Shared', value: 'with the Python install, same copy' }
			]}
		/>
		<div class="row">
			<button type="button" disabled={manageReason !== null} aria-describedby={manageReason ? domId(p, 0) : undefined} onclick={onReveal}
				><Icon name="folder" />Reveal</button
			>
			<button type="button" class="danger" disabled={manageReason !== null} aria-describedby={manageReason ? domId(p, 0) : undefined} onclick={onRemove}
				><Icon name="trash" />Remove</button
			>
			{#if manageReason}<span class="meta" id={domId(p, 0)}>{manageReason}</span>{/if}
		</div>
		<p class="meta">The Python install uses the same copy. Scans fall back to fast mode after it is removed, until you download it again.</p>
	{:else if v === 'override'}
		<Callout
			title="CLOAKBROWSER_BINARY_PATH is set"
			text="sift uses the file below and offers no download. Unset the variable to use a downloaded copy."
		/>
		<div class="row kvrow">
			<KvLine label="Override" items={[{ key: 'Path', value: path ?? 'unknown' }]} />
			<span class="meta mono">SET BY</span><Tag variant="caution"><Icon name="lock" />Environment variable</Tag>
		</div>
		<div class="row">
			<button type="button" disabled={manageReason !== null} aria-describedby={manageReason ? domId(p, 0) : undefined} onclick={onReveal}
				><Icon name="folder" />Reveal</button
			>
			{#if manageReason}<span class="meta" id={domId(p, 0)}>{manageReason}</span>{/if}
		</div>
	{:else if v === 'override_missing'}
		<Callout
			tone="danger"
			title="The browser file is not there"
			text="CLOAKBROWSER_BINARY_PATH points to a file that does not exist, so scans that need the browser cannot run. Fix the path or unset the variable, then restart sift."
		/>
		<div class="row kvrow">
			<KvLine label="Override" items={[{ key: 'Path', value: path ?? 'unknown' }]} />
			<span class="meta mono">SET BY</span><Tag variant="caution"><Icon name="lock" />Environment variable</Tag>
		</div>
		<div class="row">
			<button type="button" class="primary" onclick={onFastMode}>Scan in fast mode</button>
			<button type="button" onclick={onCheckAgain}><Icon name="refresh-cw" />Check again</button>
		</div>
		<p class="meta">{FAST_MODE_ALONE}</p>
	{:else if v === 'unsupported'}
		<p class="lead">
			CloakHQ does not publish a browser build for this platform{#if platform}&nbsp;(detected: {platform}){/if}, so there is nothing to download.
		</p>
		<div class="row"><button type="button" class="primary" onclick={onFastMode}>Scan in fast mode</button></div>
		<p class="meta">{FAST_MODE_ALONE}</p>
	{:else if v === 'verification_failed'}
		<Callout
			tone="danger"
			alert
			title="Verification failed: possible tampering"
			text="The download did not match its signature. It was deleted and will not be retried from another source. Nothing was installed."
		/>
		{#if detailText}
			<details class="det">
				<summary><Icon name="chevron-right" />Details</summary>
				<pre class="raw wrap-anywhere">{detailText}</pre>
			</details>
		{/if}
		<div class="row">
			<button type="button" class="primary" onclick={onFastMode}>Scan in fast mode</button>
			{#if detailText}<button type="button" onclick={() => onCopyDetails(detailText)}><Icon name="copy" />Copy details</button>{/if}
		</div>
		<p class="meta">{FAST_MODE_ALONE}</p>
	{:else if v === 'blocked'}
		<Callout
			tone="danger"
			alert
			title="Windows stopped the browser from starting"
			text="The browser is installed, but Windows did not let it run. This can happen with programs Windows does not recognise. Scans still work without it, in fast mode."
		/>
		<div class="row"><button type="button" class="primary" onclick={onFastMode}>Scan in fast mode</button></div>
		<p class="meta">{FAST_MODE_ALONE}</p>
		{#if detailText}
			<details class="det">
				<summary><Icon name="chevron-right" />Details</summary>
				<pre class="raw wrap-anywhere">{detailText}</pre>
				<div class="row"><button type="button" class="sm" onclick={() => onCopyDetails(detailText)}><Icon name="copy" />Copy details</button></div>
			</details>
		{/if}
	{/if}
</div>

<style>
	.bcard {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		max-width: 46rem;
		padding: var(--s-4) var(--s-5);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.bhead {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.bhead .i {
		display: inline-flex;
		color: var(--primary);
	}
	.name {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	.name strong {
		font-size: var(--t-title);
		font-weight: 600;
	}
	.spacer {
		flex: 1;
	}
	.st {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
	}
	.lead {
		margin: 0;
		color: var(--ink-2);
		max-width: 62ch;
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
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
	.det[open] summary :global(.icon) {
		transform: rotate(90deg);
	}
</style>
