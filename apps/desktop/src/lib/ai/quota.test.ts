import { describe, expect, it } from 'vitest';
import type { CloudQuota } from '../api/types';
import { pauseBanner, quotaLine, resetTime, resumeAnchors } from './quota';

const daily = (remaining: number): CloudQuota => ({
	kind: 'daily_free',
	used: 50 - remaining,
	limit: 50,
	remaining,
	resets_at: '2026-12-09T00:00:00Z'
});
const opts = { provider: 'openrouter', timeZone: 'Asia/Kolkata' };

describe('resetTime', () => {
	it('shows the reset on the local clock, 24-hour', () => {
		expect(resetTime('2026-12-09T00:00:00Z', 'Asia/Kolkata')).toBe('05:30');
		expect(resetTime('2026-12-09T00:00:00Z', 'UTC')).toBe('00:00');
		expect(resetTime('not a date')).toBeNull();
	});
});

describe('quotaLine', () => {
	it('says how many free requests are left and what a scan uses', () => {
		expect(quotaLine(daily(37), { ...opts, found: null })).toEqual({
			tone: 'caution',
			text: 'Your OpenRouter key has 37 free AI requests left today (resets 05:30). A scan uses about one per account found. Pages past the limit wait for the reset. Nothing is lost.'
		});
		const plenty: CloudQuota = { kind: 'daily_free', used: 100, limit: 1000, remaining: 900, resets_at: '2026-12-09T00:00:00Z' };
		expect(quotaLine(plenty, { ...opts, found: null })).toEqual({
			tone: 'info',
			text: 'Your OpenRouter key has 900 free AI requests left today (resets 05:30). A scan uses about one per account found.'
		});
	});

	it('uses a known username’s found count as the estimate', () => {
		const line = quotaLine(daily(37), { ...opts, found: 97 });
		expect(line?.tone).toBe('caution');
		expect(line?.text).toContain('This username has 97 found accounts, so a scan uses about 97.');
		expect(quotaLine(daily(37), { ...opts, found: 12 })?.tone).toBe('info');
		expect(quotaLine(daily(37), { ...opts, found: 1 })?.text).toContain('1 found account,');
	});

	it('warns, never blocks, when nothing is left', () => {
		const line = quotaLine(daily(0), { ...opts, found: 3 });
		expect(line?.tone).toBe('caution');
		expect(line?.text).toMatch(/^Your OpenRouter key has no free AI requests left today \(resets 05:30\)\./);
	});

	it('says a paid model spends credit, and says nothing when unknown', () => {
		expect(quotaLine({ kind: 'paid' }, { ...opts, found: null })).toEqual({
			tone: 'info',
			text: 'This OpenRouter model is not free: every page it reads is charged to your OpenRouter credit.'
		});
		expect(quotaLine({ kind: 'unknown' }, { ...opts, found: null })).toBeNull();
		expect(quotaLine({ kind: 'unknown', reason: 'x' }, { ...opts, found: 5 })).toBeNull();
		expect(quotaLine(null, { ...opts, found: null })).toBeNull();
	});
});

describe('pauseBanner', () => {
	const tz = 'Asia/Kolkata';

	it('appears only when the AI paused, and stays neutral when the cause is unknown', () => {
		expect(pauseBanner(false, 4, null)).toBeNull();
		expect(pauseBanner(true, 4, null)).toEqual({
			text: 'AI paused: the provider stopped accepting requests. Its limit was reached or the account is out of credit. 4 pages are queued and nothing is lost.',
			resumeDisabled: false,
			note: null
		});
		expect(pauseBanner(true, 1, { kind: 'unknown' })?.text).toContain('1 page is queued');
	});

	it('names a daily limit only when it is one, and turns Resume AI off until the reset', () => {
		expect(pauseBanner(true, 12, daily(0), { cause: 'usage_limit', timeZone: tz })).toEqual({
			text: "AI paused: the provider's daily limit for free requests was reached. 12 pages are queued and nothing is lost.",
			resumeDisabled: true,
			note: 'Available after 05:30'
		});
		expect(pauseBanner(true, 12, daily(3), { cause: 'usage_limit', timeZone: tz })).toMatchObject({ resumeDisabled: false, note: null });
		expect(pauseBanner(true, 12, { kind: 'unknown' }, { cause: 'usage_limit' })?.text).toMatch(
			/^AI paused: the provider's request limit was reached\./
		);
		// Unknown cause, but the free count is known spent: still off.
		expect(pauseBanner(true, 12, daily(0), { timeZone: tz })).toMatchObject({ resumeDisabled: true, note: 'Available after 05:30' });
	});

	it('asks for credit first when the account is out of credit, and says to wait after a long wait', () => {
		const credit = pauseBanner(true, 5, { kind: 'paid' }, { cause: 'no_credit' });
		expect(credit?.text).toBe('AI paused: the provider account is out of credit. 5 pages are queued and nothing is lost.');
		expect(credit?.note).toBe('Add credit with the provider first, then press Resume AI.');
		expect(credit?.text).not.toMatch(/daily/);
		const wait = pauseBanner(true, 5, null, { cause: 'long_wait' });
		expect(wait?.text).toMatch(/asked for a long wait/);
		expect(wait?.note).toBe('Try Resume AI again in a few minutes.');
	});

	it('keeps Resume AI off while the scan is still running', () => {
		expect(pauseBanner(true, 3, null, { cause: 'usage_limit', running: true })).toMatchObject({
			resumeDisabled: true,
			note: 'Resume AI is available when this scan finishes.'
		});
	});
});

describe('resumeAnchors', () => {
	it('sends no anchors to a hosted model, which cannot build an anchored profile', () => {
		const anchors = [{ field: 'email', value: 'a@b.c' }];
		expect(resumeAnchors(anchors, true)).toEqual([]);
		expect(resumeAnchors(anchors, false)).toEqual(anchors);
	});
});
