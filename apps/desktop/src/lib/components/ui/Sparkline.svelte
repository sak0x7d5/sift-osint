<!--
	Sparkline (TAURI_UI_DESIGN.md 5.6, 11.3: run rate only). An SVG polyline in
	a fixed viewBox; the box scales with CSS, the points are SVG attributes, so
	nothing writes a style. `label` is the sentence a screen reader gets
	("Rate over the run, now 5.7 sites per second").
-->
<script lang="ts">
	import { sparkPoints } from './sparkline';

	let { values, label }: { values: readonly number[]; label: string } = $props();

	const W = 120;
	const H = 24;
	const points = $derived(sparkPoints(values, W, H));
</script>

<svg class="spark" viewBox="0 0 {W} {H}" preserveAspectRatio="none" role="img" aria-label={label} focusable="false">
	<polyline {points} />
</svg>

<style>
	.spark {
		display: block;
		width: 7.5rem;
		height: 1.5rem;
		flex: none;
	}
	polyline {
		fill: none;
		stroke: var(--primary);
		stroke-width: 1.5;
		stroke-linejoin: round;
		stroke-linecap: round;
		vector-effect: non-scaling-stroke;
	}
</style>
