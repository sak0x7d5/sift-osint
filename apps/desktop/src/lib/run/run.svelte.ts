// The live run, shared by every screen. It lives at module level so
// moving between screens never loses a running scan.
//
// The state is `$state.raw`: the reducer returns a new object per batch and
// the store replaces it, rather than paying for deep reactivity over
// thousands of rows.

import { initialRunState, reduceBatch, type Finding, type RunState } from './reducer';
import { FixturePlayer, FrameBatcher, parseJsonl } from './player';
import { initialTrace, reduceTrace, type RunTrace } from './trace';
import { runClock } from './clock';
import { attachJob, cancelJob, startScan } from '../api/client';
import type { JobStarted, ScanEvent, ScanRequest } from '../api/types';

class RunStore {
	state: RunState = $state.raw(initialRunState());
	/** True while the recorded-scan player is feeding events. */
	replaying = $state(false);
	/** Where the events come from: a recorded scan (a preview, nothing is
	 * fetched or saved) or a live engine channel. Null before any run. */
	source: 'recording' | 'live' | null = $state(null);
	/** Arrival times, analysis start/end and the last raw events (trace.ts). */
	trace: RunTrace = $state.raw(initialTrace());
	/** Wall time (ms) the last batch of events was received: lets the Scan
	 * screen's clock keep moving between events on a live run (clock.ts). */
	lastEventWall: number | null = $state.raw(null);
	/** How fast the run clock runs against the wall: 1, or a preview's speed. */
	#speed = 1;

	#batcher = new FrameBatcher((events) => {
		this.state = reduceBatch(this.state, events);
		this.trace = reduceTrace(this.trace, events);
		if (events.length > 0) this.lastEventWall = Date.now();
	});
	#player: FixturePlayer | null = null;
	/** The live job's id, known from `start_scan`'s answer before its first event. */
	#liveJob: string | null = null;

	get running(): boolean {
		return this.state.status === 'running';
	}

	/** The run clock now: ms since the run started. It moves by itself between
	 * events, and stands still once the run has ended. */
	clock(): number {
		const arrived = this.lastEventWall;
		const wall = arrived === null ? 0 : arrived + (Date.now() - arrived) * this.#speed;
		return runClock(this.state.last_at, arrived, wall, this.running);
	}

	/** `kept`: rows the next run starts with (see `initialRunState`). */
	reset(kept: readonly Finding[] = []): void {
		this.#player?.stop();
		this.#player = null;
		this.replaying = false;
		this.#batcher.clear();
		this.state = initialRunState(kept);
		this.trace = initialTrace();
		this.lastEventWall = null;
		this.#speed = 1;
		this.source = null;
		this.#liveJob = null;
	}

	/** Start a live scan: the engine's events feed the same reducer the
	 * recorded player uses. Resolves once the engine accepted the run;
	 * rejects with its AppError (busy, invalid_input, ...) otherwise.
	 * `kept`: for a run over some of the sites, the rows of all the others. */
	async start(request: ScanRequest, kept: readonly Finding[] = []): Promise<JobStarted> {
		this.reset(kept);
		this.source = 'live';
		try {
			const started = await startScan(request, (event) => this.push(event));
			this.#liveJob = started.job_id;
			return started;
		} catch (error) {
			this.source = null;
			throw error;
		}
	}

	/** A window that reloaded mid-scan: the engine replays the run so far,
	 * then continues live (TAURI_UI_PLAN.md 4.6). False when there was
	 * nothing to attach to. */
	async attach(jobId: string): Promise<boolean> {
		if (this.state.status !== 'idle') return false;
		this.reset();
		this.source = 'live';
		this.#liveJob = jobId;
		try {
			await attachJob(jobId, (event) => this.push(event));
			return true;
		} catch {
			this.reset();
			return false;
		}
	}

	/** Entry point for a Tauri channel and the player. */
	push(event: ScanEvent): void {
		this.#batcher.push(event);
	}

	/** Developer tool: replay a recorded JSON-lines stream. */
	play(jsonl: string, speed = 0.25): void {
		this.reset();
		const events = parseJsonl(jsonl);
		this.replaying = true;
		this.source = 'recording';
		this.#speed = speed;
		this.#player = new FixturePlayer(events, {
			speed,
			onEvent: (event) => this.push(event),
			onDone: () => {
				this.#batcher.flushNow();
				this.replaying = false;
			}
		});
		this.#player.start();
	}

	/** Stop. For a real scan this is `cancel_job`, and the ENGINE sends
	 * `run_finished { interrupted }`. During a replay there is no engine, so
	 * the player stands in for it and sends that one event itself. */
	stop(): void {
		if (this.source === 'live') {
			const id = this.state.job_id ?? this.#liveJob;
			const ended = this.state.status === 'finished' || this.state.status === 'lost';
			if (id !== null && !ended) void cancelJob(id).catch(() => undefined);
			return;
		}
		if (!this.#player) return;
		this.#player.stop();
		this.#player = null;
		this.replaying = false;
		this.#batcher.flushNow();
		const s = this.state;
		if (s.status !== 'running' || s.job_id === null) return;
		this.push({
			seq: s.last_seq + 1,
			job_id: s.job_id,
			at: s.last_at,
			type: 'run_finished',
			outcome: 'interrupted',
			exit_code: 130
		});
		this.#batcher.flushNow();
	}
}

export const run = new RunStore();
