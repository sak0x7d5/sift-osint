<!--
	A date for people (TAURI_UI_DESIGN.md 11.2-4): "3 days ago · 15 Nov", the
	relative part first and the plain date quieter. `withTime` is the header
	form ("3 days ago 15 Nov, 21:40"). ISO only in `datetime=`; the full date
	and time is in the tooltip. No date → "never"; a bad one → "unknown".
-->
<script lang="ts">
	import { dateTimeLabel, parseDate, plainDate, relativeLabel } from '#lib/format.ts';
	import Tooltip from './Tooltip.svelte';

	type Props = { iso: string | null | undefined; withTime?: boolean; now?: Date };
	let { iso, withTime = false, now }: Props = $props();

	const parsed = $derived(parseDate(iso));
	const at = $derived(now ?? new Date());
	const rel = $derived(relativeLabel(iso, at));
	const plain = $derived.by(() => {
		if (!withTime) return plainDate(iso, at);
		const full = dateTimeLabel(iso);
		// "15 Nov, 21:40" this year: drop the year the full form carries.
		return parsed && parsed.getFullYear() === at.getFullYear() ? full.replace(` ${parsed.getFullYear()},`, ',') : full;
	});
</script>

{#if parsed}
	<Tooltip text={dateTimeLabel(iso)} focusable>
		{#snippet children()}
			<!-- Spaces as expressions: Svelte drops whitespace at the edges of a
			     tag's content, which once turned " · " into "·" with no gap. -->
			<time datetime={parsed.toISOString()}
				><span class="rel">{rel}</span>{' '}{#if !withTime}<span class="sep" aria-hidden="true">·</span>{' '}{/if}<span
					class="plain">{plain}</span
				></time
			>
		{/snippet}
	</Tooltip>
{:else}
	<span class="none">{parsed === null ? 'never' : 'unknown'}</span>
{/if}

<style>
	time,
	.rel,
	.plain {
		white-space: nowrap;
	}
	.rel {
		color: var(--ink-1);
	}
	.plain,
	.sep,
	.none {
		color: var(--ink-2);
	}
</style>
