// Feeding events to the reducer without drowning the page: a scan can emit
// hundreds of events a second, and one re-render each would freeze the window.
//
// `FrameBatcher` queues events from any source (a Tauri channel later, the
// fixture player now) and hands them over once per animation frame, so a
// burst of 300 results is one render, not 300.
//
// `FixturePlayer` replays a recorded JSON-lines stream on a timer, honouring
// each event's `at` (scaled by `speed`). It is the M0 stand-in for the engine.

import type { ScanEvent } from '../api/types';

export function parseJsonl(text: string): ScanEvent[] {
	const events: ScanEvent[] = [];
	for (const [index, line] of text.split(/\r?\n/).entries()) {
		const trimmed = line.trim();
		if (trimmed === '') continue;
		try {
			events.push(JSON.parse(trimmed) as ScanEvent);
		} catch (error) {
			throw new Error(`Fixture line ${index + 1} is not JSON: ${String(error)}`);
		}
	}
	return events;
}

type FrameScheduler = {
	request: (callback: () => void) => number;
	cancel: (handle: number) => void;
};

const browserFrames: FrameScheduler = {
	request: (callback) =>
		typeof requestAnimationFrame === 'function'
			? requestAnimationFrame(() => callback())
			: (setTimeout(() => callback(), 16) as unknown as number),
	cancel: (handle) =>
		typeof cancelAnimationFrame === 'function' ? cancelAnimationFrame(handle) : clearTimeout(handle)
};

export class FrameBatcher {
	#queue: ScanEvent[] = [];
	#handle: number | null = null;
	readonly #flush: (events: ScanEvent[]) => void;
	readonly #frames: FrameScheduler;

	constructor(flush: (events: ScanEvent[]) => void, frames: FrameScheduler = browserFrames) {
		this.#flush = flush;
		this.#frames = frames;
	}

	push(event: ScanEvent): void {
		this.#queue.push(event);
		if (this.#handle === null) {
			this.#handle = this.#frames.request(() => this.flushNow());
		}
	}

	flushNow(): void {
		if (this.#handle !== null) {
			this.#frames.cancel(this.#handle);
			this.#handle = null;
		}
		if (this.#queue.length === 0) return;
		const batch = this.#queue;
		this.#queue = [];
		this.#flush(batch);
	}

	clear(): void {
		if (this.#handle !== null) this.#frames.cancel(this.#handle);
		this.#handle = null;
		this.#queue = [];
	}
}

export type PlayerOptions = {
	/** 1 = real time; 4 = four times faster. */
	speed?: number;
	onEvent: (event: ScanEvent) => void;
	onDone?: () => void;
};

export class FixturePlayer {
	readonly #events: ScanEvent[];
	readonly #options: PlayerOptions;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#index = 0;
	#startedAt = 0;

	constructor(events: ScanEvent[], options: PlayerOptions) {
		this.#events = events;
		this.#options = options;
	}

	get playing(): boolean {
		return this.#timer !== null;
	}

	start(): void {
		this.stop();
		this.#index = 0;
		this.#startedAt = Date.now();
		this.#tick();
	}

	stop(): void {
		if (this.#timer !== null) clearTimeout(this.#timer);
		this.#timer = null;
	}

	#tick = (): void => {
		this.#timer = null;
		const speed = this.#options.speed ?? 1;
		const elapsed = (Date.now() - this.#startedAt) * speed;
		while (this.#index < this.#events.length) {
			const event = this.#events[this.#index];
			if (!event || event.at > elapsed) break;
			this.#index += 1;
			this.#options.onEvent(event);
		}
		const next = this.#events[this.#index];
		if (!next) {
			this.#options.onDone?.();
			return;
		}
		const wait = Math.max(0, (next.at - elapsed) / speed);
		this.#timer = setTimeout(() => this.#tick(), Math.min(wait, 250));
	};
}
