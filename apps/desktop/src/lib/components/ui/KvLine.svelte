<!--
	KvLine (TAURI_UI_DESIGN.md 11.3): a mono metadata line of KEY value pairs,
	e.g. SCANNED 3 days ago 15 Nov, 21:40 · SITES 700. A description list, so a
	screen reader hears each key with its value. `quiet` is a quieter second
	part (the plain date after a relative one). `time` renders a RelativeTime
	instead of `value`; `caps` sets a value in the label caps (a state word like
	BUILT, matching the tag that says it elsewhere). Values are text only.
-->
<script lang="ts" module>
	export type KvItem = { key: string; value?: string | number; quiet?: string; time?: string | null; caps?: boolean };
</script>

<script lang="ts">
	import RelativeTime from './RelativeTime.svelte';

	let { items, label }: { items: readonly KvItem[]; label?: string } = $props();
</script>

<dl class="kv" aria-label={label}>
	{#each items as item, i (i)}
		<div class="pair">
			<dt>{item.key}</dt>
			<dd>
				{#if item.time !== undefined}<RelativeTime iso={item.time} withTime />{:else}<span class="v wrap-anywhere" class:caps={item.caps}
						>{item.value ?? ''}</span
					>{/if}{#if item.quiet}<span class="quiet">{item.quiet}</span>{/if}
			</dd>
		</div>
	{/each}
</dl>

<style>
	.kv {
		display: flex;
		flex-wrap: wrap;
		gap: 0.25rem 1.25rem;
		margin: 0;
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
		letter-spacing: 0.04em;
	}
	.pair {
		display: inline-flex;
		align-items: baseline;
		gap: 0.4rem;
		min-width: 0;
	}
	dt {
		color: var(--ink-2);
		text-transform: uppercase;
	}
	dd {
		margin: 0;
		display: inline-flex;
		gap: 0.4rem;
		align-items: baseline;
		min-width: 0;
	}
	.v {
		color: var(--ink-1);
		font-weight: 500;
	}
	.v.caps {
		text-transform: uppercase;
	}
	/* A date may break between its relative and plain parts in a narrow
	 * panel; each part stays whole (RelativeTime keeps them nowrap). */
	dd :global(time) {
		white-space: normal;
	}
	.quiet {
		color: var(--ink-2);
	}
</style>
