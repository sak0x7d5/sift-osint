<!--
	The progress bar and the speed in one drawing. It fills from left to right as
	sites answer, and its height is how fast they answered there. A stretch that
	was slow stays low, so a block or a lost connection can be seen afterwards.
	It moves by itself, so a stall is seen as it happens. Decorative to a screen
	reader: the element around it is the progress bar.
-->
<script lang="ts">
	import { speedAt } from '#lib/run/speed.ts';

	type Props = {
		/** When each answer arrived, in ms on the run clock, in order. */
		arrivals: readonly { at: number }[];
		/** The run clock now. */
		now: () => number;
		/** Sites are still being checked. */
		going: boolean;
		/** Sites that had their answer before this run. */
		restored: number;
		total: number;
	};

	let { arrivals, now, going, restored, total }: Props = $props();

	const WIDTH = 1000;
	const HEIGHT = 44;
	/** Points the whole width is drawn with. */
	const STEPS = 150;
	/** Seconds the speed is smoothed over, so the line shows a shape. */
	const COARSE = 2.5;
	let area: SVGPathElement | undefined = $state();
	let line: SVGPathElement | undefined = $state();
	let bar: SVGRectElement | undefined = $state();

	/** The scale and the filled length are kept between frames, so they glide. */
	let top = 8;
	let filled = -1;
	/** The speed at each point that is passed: it never changes again. */
	let past: number[] = [];
	let size = 0;

	/** Draws one frame; true once nothing in it moves any more. */
	function draw(calm: boolean): boolean {
		if (!area || !line || !bar) return true;
		const done = arrivals.length;
		const step = Math.max(1, total / STEPS);
		if (step !== size || past.length * step > done) {
			past = [];
			size = step;
		}
		if (filled < 0 || calm) filled = done;
		filled += (done - filled) * 0.12;
		while ((past.length + 1) * step <= done) {
			const at = arrivals[Math.ceil((past.length + 1) * step) - 1]?.at ?? 0;
			past.push(speedAt(arrivals, at, COARSE));
		}
		// Once it is over the last height stays: the drop to nothing says nothing.
		const here = going ? speedAt(arrivals, now(), COARSE) : (past.at(-1) ?? 0);
		const goal = Math.max(8, here, ...past) * 1.05;
		top += (goal - top) * (calm ? 1 : 0.1);
		const x = (n: number) => ((WIDTH * (restored + n)) / Math.max(1, total)).toFixed(1);
		const y = (v: number) => (HEIGHT - (HEIGHT - 2) * Math.min(1, v / top)).toFixed(1);
		const points = [`${x(0)} ${HEIGHT}`];
		past.forEach((v, i) => {
			if ((i + 1) * step < filled) points.push(`${x((i + 1) * step)} ${y(v)}`);
		});
		points.push(`${x(filled)} ${y(here)}`);
		const path = `M${points.join('L')}`;
		line.setAttribute('d', path);
		area.setAttribute('d', `${path}L${x(filled)} ${HEIGHT}Z`);
		bar.setAttribute('width', x(filled));
		return Math.abs(done - filled) < 0.5 && Math.abs(goal - top) < 0.05;
	}

	// Runs while sites are checked, and a moment longer until it has settled. It
	// reads what it draws in the frames, so an answer does not start it again.
	$effect(() => {
		if (!area || !line || !bar) return;
		const moving = going;
		const calm = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
		if (calm) {
			const first = setTimeout(() => draw(true), 0);
			if (!moving) return () => clearTimeout(first);
			// A new picture every second, nothing in between.
			const timer = setInterval(() => draw(true), 1000);
			return () => {
				clearTimeout(first);
				clearInterval(timer);
			};
		}
		let frame = requestAnimationFrame(function loop() {
			if (!draw(false) || moving) frame = requestAnimationFrame(loop);
		});
		return () => cancelAnimationFrame(frame);
	});
</script>

<svg viewBox="0 0 {WIDTH} {HEIGHT + 3}" preserveAspectRatio="none" aria-hidden="true" focusable="false">
	<path bind:this={area} class="area" />
	<path bind:this={line} class="line" />
	<rect y={HEIGHT} width={WIDTH} height="3" class="rest" />
	<rect bind:this={bar} y={HEIGHT} width="0" height="3" class="bar" />
</svg>

<style>
	svg {
		display: block;
		width: 100%;
		height: 47px;
	}
	.area {
		fill: color-mix(in srgb, var(--primary) 16%, transparent);
	}
	.line {
		fill: none;
		stroke: var(--primary);
		stroke-width: 1.5;
		stroke-linejoin: round;
		vector-effect: non-scaling-stroke;
	}
	.rest {
		fill: var(--line);
	}
	.bar {
		fill: var(--primary);
	}
</style>
