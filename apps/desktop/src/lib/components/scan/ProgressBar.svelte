<!--
	How far along something is (sites checked, pages read). Not a status bar:
	it never splits a total into kinds (TAURI_UI_DESIGN.md 11.2-2). The fill
	is an SVG rect whose `width` attribute is set, so nothing is inline style.
-->
<script lang="ts">
	let { value, max, label }: { value: number; max: number; label: string } = $props();

	const W = 1000;
	const fill = $derived(max > 0 ? Math.round((Math.min(Math.max(value, 0), max) / max) * W) : 0);
</script>

<div class="progress" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={max} aria-valuenow={value}>
	<svg viewBox="0 0 {W} 4" preserveAspectRatio="none" aria-hidden="true" focusable="false">
		<rect class="track" x="0" y="0" width={W} height="4" />
		<rect class="fill" x="0" y="0" width={fill} height="4" />
	</svg>
</div>

<style>
	.progress {
		display: block;
		height: 3px;
		min-width: 0;
	}
	svg {
		display: block;
		width: 100%;
		height: 100%;
	}
	.track {
		fill: var(--line);
	}
	.fill {
		fill: var(--primary);
	}
</style>
