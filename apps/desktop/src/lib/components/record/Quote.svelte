<!--
  How a page says a fact: the line it is on, with the fact's own words marked,
  under the page's name for that part. Scanned text: interpolated only.
-->
<script lang="ts">
	import type { Words } from '#lib/api/types.ts';

	let { words }: { words: Words } = $props();
	const part = $derived(words.place === 'text' ? 'On the page' : (words.label ?? 'Profile').replaceAll('_', ' '));
</script>

{#if words.place === 'reworded'}
	<p class="quote none">The page doesn't say it in these words.</p>
{:else}
	<blockquote class="quote" data-testid="quote">
		<span class="part">{part.charAt(0).toUpperCase() + part.slice(1)}</span>
		<span class="line wrap-anywhere">{words.before}<mark>{words.said}</mark>{words.after}</span>
	</blockquote>
{/if}

<style>
	.quote {
		margin: 0;
		padding-left: var(--s-2);
		border-left: 2px solid var(--line-strong);
		font-size: var(--t-meta);
		line-height: 1.45;
		color: var(--ink-2);
	}
	.part {
		display: block;
	}
	.line {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 6;
		line-clamp: 6;
		overflow: hidden;
		white-space: pre-line;
	}
	mark {
		background: color-mix(in srgb, var(--primary) 22%, transparent);
		color: var(--ink-1);
		border-radius: var(--r-1);
		padding: 0 0.1em;
	}
</style>
