<!--
	Skeleton (loading rows or a block; no spinner). The shapes are aria-hidden;
	one polite status line says "Loading <what>" once. The pulse is opacity
	only and stops under reduced motion (app.css).
-->
<script lang="ts">
	type Props = { rows?: number; block?: boolean; label?: string };
	let { rows = 3, block = false, label = 'Loading' }: Props = $props();
</script>

<div class="skeleton" role="status">
	<span class="visually-hidden">{label}</span>
	{#if block}
		<span class="shape block" aria-hidden="true"></span>
	{:else}
		{#each { length: Math.max(1, rows) } as _, i (i)}
			<span class="shape row" class:short={i % 3 === 2} aria-hidden="true"></span>
		{/each}
	{/if}
</div>

<style>
	.skeleton {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.shape {
		display: block;
		background: var(--raise-2);
		border-radius: var(--r-1);
		animation: pulse 1.4s var(--ease) infinite alternate;
	}
	.row {
		height: calc(var(--row-h) - var(--s-2));
	}
	.row.short {
		width: 60%;
	}
	.block {
		height: 8rem;
		border-radius: var(--r-2);
	}
	@keyframes pulse {
		from {
			opacity: 1;
		}
		to {
			opacity: 0.5;
		}
	}
</style>
