<!--
	How fast answers are coming in. While sites are being checked it shows the
	last minute and moves by itself, so a stall is seen as it happens: the line
	falls to zero. Once they are done it slides out to the whole scan and stops.
	Decorative (aria-hidden): the number beside it says the speed in words.
-->
<script lang="ts">
	import { speedAt } from '#lib/run/speed.ts';

	type Props = {
		/** When each answer arrived, in ms on the run clock, in order. */
		arrivals: readonly { at: number }[];
		/** The run clock now. */
		now: () => number;
		/** When the sites started, and when they were done (or the run ended). */
		from: number;
		end: number;
		moving: boolean;
	};

	let { arrivals, now, from, end, moving }: Props = $props();

	const HEIGHT = 60;
	/** What is shown while moving. */
	const SPAN = 60_000;
	const POINTS = 128;
	let width = $state(320);
	let area: SVGPathElement | undefined = $state();
	let line: SVGPathElement | undefined = $state();
	let dot: SVGCircleElement | undefined = $state();

	// What is on screen now: the drawn span and the height of the scale. Kept
	// between redraws, so a change glides instead of jumping.
	let left: number | null = null;
	let right: number | null = null;
	let top = 8;

	$effect(() => {
		const drawn = { area, line, dot };
		if (!drawn.area || !drawn.line || !drawn.dot) return;
		const [areaEl, lineEl, dotEl] = [drawn.area, drawn.line, drawn.dot];
		const w = width;
		const calm = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

		/** One frame. True once nothing is left to move. */
		const draw = (): boolean => {
			const to = moving ? Math.max(now(), right ?? 0) : end;
			const since = moving ? to - SPAN : from;
			const glide = moving || calm ? 1 : 0.09;
			const a = left === null ? since : left + (since - left) * glide;
			const b = right === null ? to : right + (to - right) * glide;
			left = a;
			right = b;
			const points: { x: number; v: number }[] = [];
			let high = 8;
			for (let i = 0; i <= POINTS; i++) {
				const at = a + ((b - a) * i) / POINTS;
				const v = at < from ? 0 : speedAt(arrivals, at, (b - a) / POINTS / 1000);
				high = Math.max(high, v * 1.12);
				points.push({ x: (w * i) / POINTS, v });
			}
			top += (high - top) * (calm ? 1 : 0.12);
			const y = (v: number) => (HEIGHT - 3 - (HEIGHT - 10) * Math.min(1, v / top)).toFixed(1);
			const path = points.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x.toFixed(1)} ${y(p.v)}`).join('');
			lineEl.setAttribute('d', path);
			areaEl.setAttribute('d', `${path}L${w} ${HEIGHT}L0 ${HEIGHT}Z`);
			dotEl.setAttribute('cx', String(w));
			dotEl.setAttribute('cy', y(points[POINTS]?.v ?? 0));
			return !moving && Math.abs(since - a) < 5 && Math.abs(to - b) < 5 && Math.abs(high - top) < 0.02;
		};

		// Reduced motion: a new picture every second, nothing in between.
		if (calm) {
			draw();
			if (!moving) return;
			const timer = setInterval(() => void draw(), 1000);
			return () => clearInterval(timer);
		}
		let frame = 0;
		const loop = () => {
			frame = draw() ? 0 : requestAnimationFrame(loop);
		};
		loop();
		return () => cancelAnimationFrame(frame);
	});
</script>

<div class="speed-graph" bind:clientWidth={width}>
	<svg viewBox="0 0 {width} {HEIGHT}" class:moving aria-hidden="true" focusable="false">
		<defs>
			<linearGradient id="speed-fill" x1="0" x2="0" y1="0" y2="1">
				<stop offset="0" class="fill-top" /><stop offset="1" class="fill-end" />
			</linearGradient>
			<linearGradient id="speed-fade" x1="0" x2="1" y1="0" y2="0">
				<stop offset="0" class="fade-out" /><stop offset=".22" class="fade-in" />
			</linearGradient>
			<mask id="speed-mask"><rect x="-10" y="-10" width={width + 20} height={HEIGHT + 20} fill="url(#speed-fade)" /></mask>
		</defs>
		<g mask="url(#speed-mask)">
			<path bind:this={area} fill="url(#speed-fill)" /><path bind:this={line} class="line" />
		</g>
		<circle bind:this={dot} r="3.5" />
	</svg>
</div>

<style>
	.speed-graph {
		min-width: 0;
	}
	svg {
		display: block;
		width: 100%;
		height: 60px;
		overflow: visible;
	}
	.fill-top {
		stop-color: var(--primary);
		stop-opacity: 0.34;
	}
	.fill-end {
		stop-color: var(--primary);
		stop-opacity: 0;
	}
	.fade-out {
		stop-color: #fff;
		stop-opacity: 0;
	}
	.fade-in {
		stop-color: #fff;
		stop-opacity: 1;
	}
	.line {
		fill: none;
		stroke: var(--primary);
		stroke-width: 1.75;
		stroke-linejoin: round;
	}
	circle {
		fill: var(--primary);
		opacity: 0;
		filter: drop-shadow(0 0 5px var(--primary));
	}
	.moving circle {
		opacity: 1;
	}
</style>
