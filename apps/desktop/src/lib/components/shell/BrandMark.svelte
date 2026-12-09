<!--
	The app mark (corner brackets around a dot), drawn from path data in the
	bundle. Shared by the rail and the first-run Welcome so the brand is one
	thing. Decorative: the word "sift" beside it carries the name.
-->
<svg class="mark" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
	<path d="M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6" />
	<path class="dot" d="M10 12a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />
</svg>

<style>
	.mark {
		width: 1.5rem;
		height: 1.5rem;
		flex: none;
		fill: none;
		stroke: var(--primary);
		stroke-width: 2;
		stroke-linecap: square;
	}
	.dot {
		fill: var(--primary);
		stroke: none;
	}
</style>
