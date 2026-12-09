<!--
	The CloakBrowser license consent (TAURI_UI_DESIGN.md 7.5 / 7.9, plan 3.6):
	the summary in a scrollable region, Read the full license, an UNTICKED
	"I accept the CloakBrowser Binary License" box and Download, disabled until
	the box is ticked. The box lives in this component's own state, so it
	re-arms every time the card is drawn: a new session, a cancelled or failed
	download, every visit. Nothing ticks it but a click.

	`engineReason` disables Download even when ticked, with its reason shown
	(this build has no downloader).
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		/** "full" on Settings → Stealth browser, "short" on the first run (each mockup's own text). */
		summary?: 'full' | 'short';
		sizeText: string;
		engineReason?: string | null;
		onReadLicense?: () => void;
		licenseReason?: string | null;
		onDownload: () => void;
	};

	let { summary = 'full', sizeText, engineReason = null, onReadLicense, licenseReason = null, onDownload }: Props = $props();

	const p = uniquePrefix('consent');
	let accepted = $state(false);
	const reason = $derived(!accepted ? 'Tick the box to enable Download.' : engineReason);
</script>

<div class="consent">
	<div class="stack">
		{#if summary === 'full'}<span class="label">License</span>{/if}
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div class="lic" tabindex="0" role="region" aria-label="CloakBrowser Binary License summary, scrollable">
			<p>
				CloakBrowser is a proprietary Chromium build by CloakHQ, licensed separately from this MIT program. It is downloaded
				directly from CloakHQ, not shipped with this app. By downloading it you agree to CloakHQ's Binary License: no
				redistribution or modification, and its acceptable-use terms apply.
			</p>
			{#if summary === 'full'}
				<p>This is a summary. The full license is the one that applies, and it is worth reading before you agree.</p>
				<p>You can decline. Fast mode works without the browser, with the limit described under the card.</p>
			{:else}
				<p>This is a summary. The full license is the one that applies.</p>
				<p>You can decline. Fast mode works without the browser.</p>
			{/if}
		</div>
		<div class="row">
			<button
				type="button"
				class="sm"
				disabled={!onReadLicense}
				aria-describedby={domId(p, 1)}
				onclick={() => onReadLicense?.()}><Icon name="arrow-up-right" />Read the full license</button
			>
			<span class="meta" id={domId(p, 1)}>{licenseReason ?? 'Opens in your browser'}</span>
		</div>
	</div>
	<label class="check"><input type="checkbox" bind:checked={accepted} /><span>I accept the CloakBrowser Binary License</span></label>
	<div class="row">
		<button type="button" class="primary" disabled={reason !== null} aria-describedby={reason ? domId(p, 0) : undefined} onclick={onDownload}
			><Icon name="download" />Download {sizeText}</button
		>
		{#if reason}<span class="meta" id={domId(p, 0)}>{reason}</span>{/if}
	</div>
</div>

<style>
	.consent,
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.stack {
		gap: var(--s-2);
	}
	.lic {
		max-height: 6.5rem;
		overflow: auto;
		border: 1px solid var(--line);
		border-radius: var(--r-1);
		background: var(--bg);
		padding: var(--s-3);
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		color: var(--ink-2);
		font-size: var(--t-dense);
	}
	.lic p {
		margin: 0;
		max-width: 62ch;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		cursor: pointer;
		color: var(--ink-1);
	}
	.check input {
		width: 1rem;
		height: 1rem;
		margin: 0;
		accent-color: var(--primary);
	}
</style>
