<!--
	The privacy line at the top of the main area, for what is out of the
	ordinary only (see opsec.ts); with nothing to say it takes no room. Reads
	only app.status and app.settings. Rendered once by the layout, so no screen
	can forget it. The status region itself always exists, so a change (a proxy
	saved, fast mode on) is read out.
-->
<script lang="ts">
	import { app } from '#lib/app-state.svelte.ts';
	import { opsecView } from './opsec';

	const view = $derived(opsecView(app.status, app.settings));
</script>

<div role="status" aria-label="What leaves this PC">
	{#if view}
		<div class="opsec" class:danger={view.tone === 'danger'}>
			<span class="light" aria-hidden="true"></span>
			{#each view.items as item, i (item)}
				{#if i > 0}<span class="sep" aria-hidden="true">·</span>{/if}
				<span>{item}</span>
			{/each}
		</div>
	{/if}
</div>

<style>
	.opsec {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.25rem 0.75rem;
		padding: 0.4rem var(--s-5);
		border-bottom: 1px solid var(--line);
		background: color-mix(in srgb, var(--caution) 6%, var(--bg));
		font: 400 var(--t-label) / 1.4 var(--font-mono);
		letter-spacing: 0.08em;
		text-transform: uppercase;
		color: var(--ink-1);
	}
	.opsec.danger {
		background: var(--tint-danger);
	}
	.sep {
		color: var(--line-strong);
	}
	.light {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--caution);
	}
	.danger .light {
		background: var(--danger);
	}
	@media (max-width: 760px) {
		.opsec {
			padding-inline: var(--s-4);
		}
	}
</style>
