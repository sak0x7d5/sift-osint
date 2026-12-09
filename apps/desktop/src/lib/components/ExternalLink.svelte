<!--
  A link is a button that asks the engine to open the URL in the default
  browser (`open_external`, http/https only, validated in Rust). The URL is
  shown in full as text; it is never put in an href, so a `javascript:` value
  is inert text here and refused by the command.

  `inTable`: set it only inside the virtual Table. There the row is the Tab
  stop and Enter on it opens the link, so the button leaves the Tab order
  (otherwise Tab would walk every row) and the address is clipped to the
  cell. Everywhere else the button is in the Tab order and the full address
  wraps instead of being cut off.
-->
<script lang="ts">
	import { openExternal } from '#lib/api/client.ts';
	import type { AppError } from '#lib/api/types.ts';
	import { toasts } from './toasts.svelte.ts';

	let {
		url,
		label = 'Open',
		showUrl = true,
		inTable = false
	}: { url: string; label?: string; showUrl?: boolean; inTable?: boolean } = $props();

	async function open(event: MouseEvent) {
		event.stopPropagation();
		try {
			await openExternal(url);
		} catch (error) {
			const e = error as AppError;
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'warning', e.message, e.detail);
		}
	}
</script>

<span class="ext" class:full={!inTable}>
	{#if showUrl}<span class="url wrap-anywhere">{url}</span>{/if}
	<button class="open" tabindex={inTable ? -1 : undefined} onclick={open} aria-label="{label}: {url}"
		>{label} ↗</button
	>
</span>

<style>
	.ext {
		display: inline-flex;
		gap: 0.5rem;
		align-items: baseline;
		min-width: 0;
	}
	.url {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.full {
		flex-wrap: wrap;
	}
	.full .url {
		white-space: normal;
		overflow: visible;
	}
	.open {
		padding: 0 0.4rem;
		font-size: 0.8rem;
		flex: none;
	}
</style>
