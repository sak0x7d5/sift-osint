// What the Scan screen says about a hosted model's allowance (`cloud_quota`)
// before a run, and the "AI paused" banner after a run hit the provider's
// daily limit. Plain sentences for people who do not read code; the logic
// lives here so it can be tested.

import type { AnchorInput, CloudQuota } from '#lib/api/types.ts';
import { providerLabel } from './providers';
import { plural } from '../format';

/** Below this many free requests, with no better estimate, say so. */
export const LOW_FREE_REQUESTS = 50;

/** The reset moment as local "HH:MM" (24-hour), or null if unreadable.
 * `timeZone` is for tests; the app shows the PC's own clock. */
export function resetTime(iso: string, timeZone?: string): string | null {
	const at = new Date(iso);
	if (Number.isNaN(at.getTime())) return null;
	return at.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', ...(timeZone ? { timeZone } : {}) });
}

export type QuotaLine = { tone: 'info' | 'caution'; text: string };

/** The one line shown before an AI run on a hosted model, or null (nothing
 * worth saying). `found` is the username's stored found count when it was
 * scanned before: the best estimate of how many pages a run reads. Never a
 * block: a low allowance is a caution, and the run may still start. */
export function quotaLine(
	quota: CloudQuota | null,
	options: { provider: string; found: number | null; timeZone?: string }
): QuotaLine | null {
	if (!quota || quota.kind === 'unknown') return null;
	const label = providerLabel(options.provider);
	if (quota.kind === 'paid') {
		return { tone: 'info', text: `This ${label} model is not free: every page it reads is charged to your ${label} credit.` };
	}
	const at = resetTime(quota.resets_at, options.timeZone);
	const resets = at ? ` (resets ${at})` : '';
	const left =
		quota.remaining <= 0
			? `Your ${label} key has no free AI requests left today${resets}.`
			: `Your ${label} key has ${plural(quota.remaining, 'free AI request')} left today${resets}.`;
	const estimate =
		options.found !== null
			? ` This username has ${plural(options.found, 'found account')}, so a scan uses about ${options.found}.`
			: ' A scan uses about one per account found.';
	const low = options.found !== null ? quota.remaining < options.found : quota.remaining < LOW_FREE_REQUESTS;
	if (!low) return { tone: 'info', text: left + estimate };
	return { tone: 'caution', text: `${left}${estimate} Pages past the limit wait for the reset. Nothing is lost.` };
}

/** Why the provider stopped answering (`ai_job_deferred.cause`). */
export type QuotaCause = 'usage_limit' | 'no_credit' | 'long_wait';

export type PauseBanner = {
	text: string;
	/** "Resume AI" is off: a scan is still running, or the allowance is
	 * known to be spent. */
	resumeDisabled: boolean;
	/** What to do, or why Resume AI is off; null when nothing to add. */
	note: string | null;
};

const NEUTRAL = "AI paused: the provider stopped accepting requests. Its limit was reached or the account is out of credit.";

/** The banner after a run's AI was deferred because the provider stopped
 * accepting requests, or null when that did not happen. `pending` = pages
 * left waiting. Worded by the cause the engine reported; an unknown cause
 * gets the neutral sentence. */
export function pauseBanner(
	paused: boolean,
	pending: number,
	quota: CloudQuota | null,
	options: { cause?: QuotaCause | null; running?: boolean; timeZone?: string } = {}
): PauseBanner | null {
	if (!paused) return null;
	const queued = pending === 1 ? '1 page is' : `${pending} pages are`;
	const tail = ` ${queued} queued and nothing is lost.`;
	const spent = quota?.kind === 'daily_free' && quota.remaining <= 0;
	let head: string;
	let note: string | null = null;
	let disabled = false;
	switch (options.cause) {
		case 'usage_limit':
			head =
				quota?.kind === 'daily_free'
					? "AI paused: the provider's daily limit for free requests was reached."
					: "AI paused: the provider's request limit was reached.";
			if (spent) {
				const at = resetTime(quota.resets_at, options.timeZone);
				note = at ? `Available after ${at}` : 'Available after the daily reset';
				disabled = true;
			}
			break;
		case 'no_credit':
			head = 'AI paused: the provider account is out of credit.';
			note = 'Add credit with the provider first, then press Resume AI.';
			break;
		case 'long_wait':
			head = 'AI paused: the provider asked for a long wait before more requests.';
			note = 'Try Resume AI again in a few minutes.';
			break;
		default:
			head = NEUTRAL;
			if (spent) {
				const at = resetTime(quota.resets_at, options.timeZone);
				note = at ? `Available after ${at}` : 'Available after the daily reset';
				disabled = true;
			}
	}
	if (options.running) {
		return { text: head + tail, resumeDisabled: true, note: 'Resume AI is available when this scan finishes.' };
	}
	return { text: head + tail, resumeDisabled: disabled, note };
}

/** The anchors a "Resume AI" build sends. A hosted model cannot build an
 * anchored profile (the engine refuses it after reading the pages, so the
 * whole resume would end failed): there the pages are read and the profile
 * is merged without anchors. A model on this PC keeps them. */
export function resumeAnchors(anchors: readonly AnchorInput[], hostedModel: boolean): AnchorInput[] {
	return hostedModel ? [] : [...anchors];
}
