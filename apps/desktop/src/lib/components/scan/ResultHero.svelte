<!--
	The finished run's hero (TAURI_UI_DESIGN.md 7.3, section 10): the
	kicker "Scan complete" over the big "9 found", with the username under it, the total,
	hit rate and run time as a quiet line, then View in Library (primary) and
	Scan another. The live region that announces it lives on the page, once.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '#lib/components/ui/Identicon.svelte';
	import { clock, hitRate } from './scan';

	type Props = {
		username: string;
		found: number;
		total: number;
		elapsed: number;
		preview: boolean;
		onLibrary: () => void;
		onAnother: () => void;
	};

	let { username, found, total, elapsed, preview, onLibrary, onAnother }: Props = $props();
</script>

<section class="res-h" aria-label="Scan complete">
	<div class="res-l">
		<h2 class="res-head">
			<!-- The kicker stands alone on its line, as the mockup: a trailing dash
			     there read "SCAN COMPLETE —" with nothing after it. The hidden comma
			     keeps the heading one sentence for a screen reader. -->
			<span class="lead">Scan complete<span class="visually-hidden">,</span></span>
			<span class="big">{found} found</span>
			<span class="of">/ {total} · {hitRate(found, total)} · {clock(elapsed)}</span>
		</h2>
		<div class="res-who">
			<Identicon {username} size="md" />
			<span class="wrap-anywhere">{username}</span>
		</div>
		{#if preview}
			<p class="preview">Preview of a recorded scan. Nothing was fetched or saved.</p>
		{/if}
	</div>
	<div class="row">
		<button type="button" class="primary" onclick={onLibrary}><Icon name="folder" />View in Library</button>
		<button type="button" onclick={onAnother}><Icon name="radar" />Scan another</button>
	</div>
</section>

<style>
	.res-h {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		justify-content: space-between;
		gap: var(--s-4) var(--s-5);
		padding-bottom: var(--s-4);
		border-bottom: 1px solid var(--line);
	}
	.res-l {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
	}
	.res-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--s-2) var(--s-3);
		margin: 0;
		text-transform: none;
		letter-spacing: 0;
	}
	.lead {
		font: 500 var(--t-label) / 1.2 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
		color: var(--ink-2);
		flex-basis: 100%;
	}
	.big {
		font: 600 clamp(3rem, 9vw, 4.5rem) / 1 var(--font-cond);
		letter-spacing: -0.01em;
		color: var(--st-found);
	}
	.of {
		font: 400 var(--t-title) / 1.2 var(--font-mono);
		color: var(--ink-2);
	}
	.res-who {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
		font: 500 var(--t-title) / 1.2 var(--font-mono);
	}
	.preview {
		margin: 0;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
	}
</style>
