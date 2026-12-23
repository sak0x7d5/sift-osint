<!--
	Who is being checked right now, by name. Every site keeps its place while
	it is being checked and for a while after, so names do not move: a place is
	taken over only when a new site needs it. After five seconds a site shows
	how long it has been out, and when only the last sites are left the line
	above says how long they can still take (every request has a limit).
	Pointing at a name shows its square on the strip, with the name in full.

	The names are aria-hidden: thirty names changing ten times a second are
	noise to a screen reader. The sentence and the strip's progress bar say it.
	Site names are data: text only.
-->
<script lang="ts">
	import type { Check } from '#lib/run/reducer.ts';

	type Props = {
		checks: readonly Check[];
		board: readonly (number | null)[];
		/** The sentence: what the scan is doing. */
		status: string;
		/** Seconds the slowest of the last sites has left, when that is known. */
		left: number | null;
		/** The run clock, in ms. */
		now: number;
		hot: number | null;
		onHot: (check: number | null) => void;
	};

	let { checks, board, status, left, now, hot, onHot }: Props = $props();

	/** An answer stays bright this long, then steps back. */
	const FRESH = 4_000;
	const SLOW = 5_000;
	const seated = $derived(board.some((place) => place !== null));

	function point(event: PointerEvent) {
		const seat = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-n]') : null;
		onHot(seat ? Number(seat.dataset.n) : null);
	}
</script>

<div class="live">
	<p>
		<span class="sq" data-k="running"></span><b>{status}</b>
		{#if left !== null}<span class="left">{left} {left === 1 ? 'second' : 'seconds'} left to answer</span>{/if}
	</p>
	{#if seated}
		<ul class="board" aria-hidden="true" onpointerover={point} onpointerleave={() => onHot(null)}>
			{#each board as index, place (place)}
				{@const check = index === null ? undefined : checks[index]}
				<li>
					{#if check}
						{@const kind = check.state === 'done' ? (check.kind ?? 'inconclusive') : check.state}
						{#key index}
							<span
								class="seat"
								data-n={index}
								data-s={kind}
								class:hot={index === hot}
								class:past={check.state !== 'running' && now - (check.ended_at ?? now) > FRESH}
							>
								<span class="sq" data-k={kind}></span><span class="name">{check.site_name}</span>
								{#if check.state === 'running' && now - check.since_at > SLOW}<em>{Math.floor((now - check.since_at) / 1000)}s</em>{/if}
							</span>
						{/key}
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
</div>

<style>
	.live {
		margin-top: var(--s-3);
		padding-top: 10px;
		border-top: 1px solid var(--line);
	}
	p {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-2);
		margin: 0;
		font: 400 var(--t-body) / 1.3 var(--font-sans);
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
	}
	b {
		font-weight: 500;
		color: var(--ink-1);
	}
	.board {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(116px, 1fr));
		gap: 0 var(--s-1);
		list-style: none;
		margin: 6px -6px 0;
		padding: 0;
	}
	li {
		height: 1.5rem;
		min-width: 0;
	}
	.seat {
		display: flex;
		align-items: center;
		gap: 7px;
		height: 1.5rem;
		padding: 0 6px;
		border-radius: var(--r-1);
		font: 400 var(--t-dense) / 1.3 var(--font-sans);
		color: var(--ink-2);
		cursor: default;
		animation: sit 260ms var(--ease);
	}
	@keyframes sit {
		from {
			opacity: 0;
			transform: translateY(5px);
		}
	}
	.seat .sq {
		width: 9px;
		height: 9px;
		box-shadow: none;
		animation: none;
	}
	.name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.seat[data-s='running'] {
		color: var(--ink-1);
	}
	.seat[data-s='found'] {
		color: var(--st-found);
		font-weight: 500;
	}
	em {
		margin-left: auto;
		font-style: normal;
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
	}
	.seat.past {
		opacity: 0.4;
		transition: opacity 1.2s;
	}
	.seat.hot {
		opacity: 1;
		background: color-mix(in srgb, var(--primary) 16%, transparent);
	}
</style>
