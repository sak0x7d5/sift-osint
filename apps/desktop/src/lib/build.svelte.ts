// Building a profile, for one username or for a person. The engine runs one
// job at a time, so there is one build, kept here rather than in a screen:
// leaving the record and coming back finds it still running, with its Stop.
//
// `builds` is that one job. `BuildPage` is what a screen with a profile on it
// holds: its anchors, its dialog, and what its Build button does.

import { buildProfile, cancelJob, cloudQuota, dataSource, toAppError } from './api/client';
import type { AnchorInput, CloudQuota, ScanEvent } from './api/types';
import { resumeAnchors, type QuotaCause } from './ai/quota';
import { app } from './app-state.svelte';
import { toasts } from './components/toasts.svelte';
import type { KnownRecord } from './library';
import { emptyLive, liveStep, type LiveBuild } from './live-profile';

export type BuildTarget = { kind: 'username' | 'person'; name: string };

const same = (a: BuildTarget | null, b: BuildTarget) => a !== null && a.kind === b.kind && a.name === b.name;

/** The last build's AI stopped on the provider's allowance: pages left
 * waiting, and why, as far as the engine could say. */
type Paused = { target: BuildTarget; waiting: number; cause: QuotaCause | null };

type Counts = {
	waiting: number;
	quota: boolean;
	cause: QuotaCause | null;
	/** Started from the banner's Resume AI. */
	resume: boolean;
};

class Builds {
	/** What is being built now; null when nothing is. */
	target: BuildTarget | null = $state.raw(null);
	/** What the build has read and decided so far, and whose it is: kept until
	 * the finished profile has been read (`settle`). */
	live: LiveBuild = $state.raw(emptyLive());
	shown: BuildTarget | null = $state.raw(null);
	paused: Paused | null = $state.raw(null);
	quota: CloudQuota | null = $state.raw(null);
	/** Rises when a build ends, so a screen showing its target reads again. */
	ended: number = $state(0);
	#job: string | null = null;

	isBuilding(target: BuildTarget): boolean {
		return same(this.target, target);
	}

	/** The profile being built for this target; null when none is. */
	liveFor(target: BuildTarget): LiveBuild | null {
		return same(this.shown, target) ? this.live : null;
	}

	/** The stored profile is on screen again: the live view gives way to it. */
	settle(target: BuildTarget): void {
		if (this.target === null && same(this.shown, target)) this.shown = null;
	}

	pausedFor(target: BuildTarget): Paused | null {
		return this.paused && same(this.paused.target, target) ? this.paused : null;
	}

	async start(target: BuildTarget, anchors: AnchorInput[], options: { rebuild: boolean; resume?: boolean }): Promise<void> {
		if (this.target !== null) {
			toasts.show('info', `A profile is already being built, for ${this.target.name}. Stop it or let it finish first.`);
			return;
		}
		this.target = target;
		this.shown = target;
		this.live = emptyLive();
		const resume = options.resume ?? false;
		const counts: Counts = { waiting: 0, quota: false, cause: null, resume };
		try {
			const started = await buildProfile(
				{
					username: target.kind === 'username' ? target.name : '',
					...(target.kind === 'person' ? { person: target.name } : {}),
					// A hosted model cannot build an anchored profile: a resume there
					// reads the pages and merges without anchors rather than end failed.
					anchors: resume ? resumeAnchors(anchors, app.status?.ai.is_cloud ?? false) : anchors,
					rebuild: options.rebuild,
					analyse_pending: true,
					diagnostics: false
				},
				(event) => this.#onEvent(event, target, counts)
			);
			if (this.isBuilding(target)) this.#job = started.job_id;
		} catch (error) {
			this.#clear();
			this.shown = null;
			const e = toAppError(error);
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'error', e.message, e.detail);
		}
	}

	stop(): void {
		if (this.#job) void cancelJob(this.#job).catch(() => {});
	}

	#clear(): void {
		this.target = null;
		this.#job = null;
	}

	#onEvent(event: ScanEvent, target: BuildTarget, counts: Counts): void {
		this.live = liveStep(this.live, event);
		switch (event.type) {
			case 'ai_job_failed':
			case 'ai_job_deferred':
				counts.waiting += 1;
				if (event.type === 'ai_job_deferred' && event.reason === 'quota_exhausted') {
					counts.quota = true;
					counts.cause = counts.cause ?? event.cause ?? null;
				}
				return;
			case 'run_finished': {
				this.#clear();
				this.#settlePause(target, counts, event.outcome);
				this.ended += 1;
				void app.refreshStatus();
				if (event.outcome === 'completed') {
					toasts.show('success', `Profile built for ${target.name}.`);
				} else if (event.outcome === 'interrupted') {
					toasts.show('info', 'Build stopped. Everything read so far is kept.');
				} else {
					toasts.show('error', `The profile was not built: ${event.error?.message ?? 'the build failed'}`, event.error?.detail);
				}
				return;
			}
		}
	}

	#settlePause(target: BuildTarget, counts: Counts, outcome: 'completed' | 'interrupted' | 'failed'): void {
		if (!counts.quota && !counts.resume) return;
		if (counts.quota) this.paused = { target, waiting: counts.waiting, cause: counts.cause };
		// A resume that did not finish leaves the pages waiting as they were.
		else if (outcome === 'completed') this.paused = null;
		cloudQuota()
			.then((quota) => (this.quota = quota))
			.catch(() => (this.quota = null));
	}
}

export const builds = new Builds();

/** Built in a component: `new BuildPage(() => target, () => record)`. */
export class BuildPage {
	/** Whether this window can build at all (a plain browser cannot). */
	readonly available = dataSource('build_profile') === 'engine';
	anchors: AnchorInput[] = $state([]);
	/** "What do you already know?": a Rebuild asks first, since it replaces the
	 * stored profile. */
	confirmOpen: boolean = $state(false);
	readonly #target: () => BuildTarget;
	readonly #record: () => KnownRecord | null;

	constructor(target: () => BuildTarget, record: () => KnownRecord | null) {
		this.#target = target;
		this.#record = record;
		// The anchors start as the stored profile's (a trust other than
		// `context` is kept as the engine reads it: `strong:email`).
		$effect(() => {
			const stored = this.#record()?.profile?.anchors ?? [];
			this.anchors = stored.map((a) => ({ field: a.trust === 'context' ? a.field : `${a.trust}:${a.field}`, value: a.value }));
		});
	}

	get running(): boolean {
		return builds.isBuilding(this.#target());
	}

	/** The profile being built, up to the moment the finished one is read. */
	get live(): LiveBuild | null {
		return builds.liveFor(this.#target());
	}

	/** Call once the record has been read again. */
	settle(): void {
		builds.settle(this.#target());
	}

	/** Whether accounts can be checked against what the user knows: only a
	 * model on this PC does that. */
	get canCheck(): boolean {
		const ai = app.status?.ai;
		return ai !== undefined && ai.configured && !ai.is_cloud;
	}

	/** The Build key and button: Rebuild asks, a first build just starts. */
	request(): void {
		const record = this.#record();
		if (!record || this.running || !this.available) return;
		if (record.profile || record.profile_unreadable) this.confirmOpen = true;
		else this.run({ rebuild: false });
	}

	run(options: { rebuild: boolean; resume?: boolean }): void {
		this.confirmOpen = false;
		if (this.#record() && !this.running) void builds.start(this.#target(), this.anchors, options);
	}

	stop(): void {
		if (this.running) builds.stop();
	}

	/** Pages the provider's allowance left waiting; null when none are. */
	paused(countsKnown: boolean): { pending: number; cause: QuotaCause | null } | null {
		const paused = this.running ? null : builds.pausedFor(this.#target());
		if (!paused) return null;
		const pending = countsKnown ? (this.#record()?.pending_analysis ?? paused.waiting) : paused.waiting;
		return pending > 0 ? { pending, cause: paused.cause } : null;
	}
}
