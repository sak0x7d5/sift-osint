<!--
	OPSEC strip (TAURI_UI_DESIGN.md 11.2-7): one always-visible line at the top
	of the main area saying what leaves this PC. Reads only app.status and
	app.settings (through opsecView). Rendered once by the layout above every
	screen, so no screen can forget it. A polite status region: it is read when
	it changes (a proxy saved, fast mode on), not on every screen.
-->
<script lang="ts">
	import { app } from '#lib/app-state.svelte.ts';
	import { opsecView } from './opsec';

	const view = $derived(opsecView(app.status, app.settings));
</script>

<div
	class="opsec"
	class:caution={view.tone === 'caution'}
	class:danger={view.tone === 'danger'}
	role="status"
	aria-label="What leaves this PC"
>
	{#each view.items as item, i (i)}
		{#if i > 0}<span class="sep" aria-hidden="true">·</span>{/if}
		<span
			class="item"
			class:t-caution={item.tone === 'caution'}
			class:t-danger={item.tone === 'danger'}
			class:lead={i === 0}
		>
			{#if i === 0}<span class="light" aria-hidden="true"></span>{/if}
			{item.text}{#if item.value}{' '}<span class="v">{item.value}</span>{/if}
		</span>
	{/each}
</div>

<style>
	.opsec {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.25rem 0.75rem;
		padding: 0.4rem var(--s-5);
		border-bottom: 1px solid var(--line);
		background: color-mix(in srgb, var(--bg) 85%, transparent);
		font: 400 var(--t-label) / 1.4 var(--font-mono);
		letter-spacing: 0.08em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.opsec.caution {
		background: color-mix(in srgb, var(--caution) 6%, var(--bg));
	}
	.opsec.danger {
		background: var(--tint-danger);
	}
	.item {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
	}
	.lead,
	.v {
		color: var(--ink-1);
		font-weight: 500;
	}
	.t-caution,
	.t-caution .v {
		color: var(--caution);
	}
	.t-danger,
	.t-danger .v {
		color: var(--danger);
	}
	.sep {
		color: var(--line-strong);
	}
	.light {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--st-found);
	}
	.caution .light {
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
