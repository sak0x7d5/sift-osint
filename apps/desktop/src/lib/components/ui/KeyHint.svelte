<!--
	A key or chord as <kbd> pills. "Mod" is the platform's command modifier:
	Ctrl on Windows/Linux, ⌘ on macOS (read out as "Command").
	Never a bare superscript letter (TAURI_UI_DESIGN.md 5.6).
-->
<script lang="ts">
	import { isMac } from '#lib/platform.ts';

	let { keys }: { keys: readonly string[] } = $props();
	const mac = isMac();
</script>

<span class="keys">
	{#each keys as key, i (i)}
		{#if key === 'Mod' && mac}
			<kbd><span aria-hidden="true">⌘</span><span class="visually-hidden">Command</span></kbd>
		{:else}
			<kbd>{key === 'Mod' ? 'Ctrl' : key}</kbd>
		{/if}
	{/each}
</span>

<style>
	.keys {
		display: inline-flex;
		gap: 2px;
		flex: none;
	}
</style>
