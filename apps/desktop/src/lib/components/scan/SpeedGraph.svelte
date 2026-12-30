<!--
	The last minute of the speed, as one thin line beside its number. It is
	there for one thing the number cannot say: whether answers are drying up,
	which is how a block or a lost connection starts. It moves by itself, so a
	stall is seen as it happens. Decorative (aria-hidden) to a screen reader.
-->
<script lang="ts">
	import { speedAt } from '#lib/run/speed.ts';

	type Props = {
		/** When each answer arrived, in ms on the run clock, in order. */
		arrivals: readonly { at: number }[];
		/** The run clock now. */
		now: () => number;
		/** When the sites started. */
		from: number;
	};

	let { arrivals, now, from }: Props = $props();

	const WIDTH = 120;
	const HEIGHT = 22;
	const SPAN = 60_000;
	const POINTS = 60;
	let line: SVGPathElement | undefined = $state();
	/** The height of the scale: kept between frames, so it glides. */
	let top = 8;

	$effect(() => {
		const el = line;
		if (!el) return;
		const calm = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
		const draw = () => {
			const to = now();
			const speeds = Array.from({ length: POINTS + 1 }, (_, i) => {
				const at = to - SPAN + (SPAN * i) / POINTS;
				return at < from ? 0 : speedAt(arrivals, at, 1);
			});
			top += (Math.max(8, ...speeds) - top) * (calm ? 1 : 0.12);
			const y = (v: number) => HEIGHT - 1 - (HEIGHT - 2) * Math.min(1, v / top);
			el.setAttribute('d', speeds.map((v, i) => `${i === 0 ? 'M' : 'L'}${(WIDTH * i) / POINTS} ${y(v).toFixed(1)}`).join(''));
		};
		draw();
		// Reduced motion: a new picture every second, nothing in between.
		if (calm) {
			const timer = setInterval(() => draw(), 1000);
			return () => clearInterval(timer);
		}
		let frame = requestAnimationFrame(function loop() {
			draw();
			frame = requestAnimationFrame(loop);
		});
		return () => cancelAnimationFrame(frame);
	});
</script>

<svg viewBox="0 0 {WIDTH} {HEIGHT}" aria-hidden="true" focusable="false"><path bind:this={line} /></svg>

<style>
	svg {
		display: block;
		width: 120px;
		height: 22px;
	}
	path {
		fill: none;
		stroke: var(--ink-2);
		stroke-width: 1.5;
		stroke-linejoin: round;
	}
</style>
