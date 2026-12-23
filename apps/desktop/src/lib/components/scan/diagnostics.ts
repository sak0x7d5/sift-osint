// The diagnostics drawer's text (TAURI_UI_DESIGN.md 7.0, TAURI_UI_PLAN.md 3.11
// and 6.6): model traces, timings and raw events as plain monospace text.
//
// Two forms. The drawer SHOWS everything the user asked to see (it is the
// `-v` panels). "Copy diagnostics" is for a bug report, so the copy never
// carries extracted facts or page text: no validated output, no raw model
// reply, no reasoning (it can quote the page), no cached evidence, no profile
// values, no message detail lines (they can hold page excerpts). It keeps
// what a bug needs: which step, which site, how long, which model, the errors.

import type { AiTrace, ScanEvent } from '../../api/types';
import type { RunState } from '../../run/reducer';
import type { RunTrace } from '../../run/trace';
import { timeline, duration } from './scan';

export type DiagTab = 'traces' | 'timings' | 'raw';

const statsLine = (t: AiTrace) => {
	const s = t.stats;
	const parts: string[] = [];
	if (s.input_tokens !== undefined) parts.push(`in ${s.input_tokens}`);
	if (s.output_tokens !== undefined) parts.push(`out ${s.output_tokens}`);
	if (s.reasoning_tokens !== undefined) parts.push(`reasoning ${s.reasoning_tokens}`);
	if (s.tokens_per_second !== undefined) parts.push(`${s.tokens_per_second.toFixed(1)} tok/s`);
	if (s.first_token_ms !== undefined) parts.push(`first token ${s.first_token_ms} ms`);
	if (s.model_load_ms !== undefined) parts.push(`load ${s.model_load_ms} ms`);
	return parts.join(' · ');
};

/** Today's `-v` panel titles, derived from the trace fields (plan 4.4). */
export function traceFlags(t: AiTrace): string[] {
	const flags: string[] = [];
	if (t.native_reasoning_expected && t.structured_reasoning !== null)
		flags.push('Reasoning field returned despite the no-reasoning prompt');
	if (t.validation_error !== null) flags.push('Output failed validation');
	return flags;
}

function traceHead(t: AiTrace): string[] {
	const where = t.phase === 'pass_one' ? `pass 1 · ${t.site_name ?? `site ${t.site_id ?? '?'}`}` : 'pass 2 · profile';
	const lines = [
		`[${where}] attempt ${t.attempt} · ${t.provider} ${t.model} · ${t.elapsed_ms} ms · max ${t.max_tokens} tokens`
	];
	const stats = statsLine(t);
	if (stats) lines.push(`  ${stats}`);
	for (const flag of traceFlags(t)) lines.push(`  ! ${flag}`);
	if (t.validation_error !== null) lines.push(`  validation: ${t.validation_error}`);
	return lines;
}

function block(title: string, text: string | null): string[] {
	if (text === null || text === '') return [];
	return [`  --- ${title}`, ...text.split(/\r?\n/).map((l) => `  ${l}`)];
}

export function tracesText(traces: readonly AiTrace[], forCopy: boolean): string {
	if (traces.length === 0) return 'No model traces. They are recorded when diagnostics are on and the model reads a page.';
	const out: string[] = [];
	for (const t of traces) {
		out.push(...traceHead(t));
		if (!forCopy) {
			out.push(...block('native reasoning', t.native_reasoning));
			out.push(...block('reasoning field', t.structured_reasoning));
			out.push(...block('validated output', t.validated_output === null ? null : JSON.stringify(t.validated_output, null, 2)));
			out.push(...block('raw reply', t.final_text));
		}
		out.push('');
	}
	return out.join('\n').trimEnd();
}

export function timingsText(s: RunState, trace: RunTrace): string {
	if (s.status === 'idle') return 'No run yet.';
	const lines = timeline(s, trace).map((step) => `${step.label.padEnd(9)} ${step.state}${step.detail ? ` (${step.detail})` : ''}`);
	lines.push('');
	lines.push(`run clock ${duration(s.last_at)} · ${s.sites.completed} / ${s.sites.total} sites · last event #${s.last_seq}`);
	if (s.sites.started_at !== null) {
		const end = s.sites.finished_at ?? s.last_at;
		const secs = (end - s.sites.started_at) / 1000;
		if (secs > 0) lines.push(`rate ${(s.sites.live_completed / secs).toFixed(1)} sites/s over ${duration(end - s.sites.started_at)}`);
	}
	const again = s.checks.filter((c) => c.again !== null).length;
	if (again > 0) lines.push(`${again} ${again === 1 ? 'site' : 'sites'} needed a second request`);
	const by = s.transport_summary;
	if (by) lines.push(`${by.routed_http} sites went over HTTP, ${by.routed_browser} needed the browser, ${by.unverified} could not be verified`);
	if (s.anomalies.length > 0) {
		lines.push('', 'ordering problems (ignored safely):', ...s.anomalies.map((a) => `  ${a}`));
	}
	if (s.lost_reason) lines.push('', `lost track: ${s.lost_reason}`);
	return lines.join('\n');
}

/** One event as one line. For the copy, the fields that can hold extracted
 * facts or page text are replaced by a count. */
export function eventLine(e: ScanEvent, forCopy: boolean): string {
	if (!forCopy) return JSON.stringify(e);
	switch (e.type) {
		case 'ai_cached_evidence':
			return JSON.stringify({ seq: e.seq, at: e.at, type: e.type, records: e.records.length });
		case 'synthesis_finished':
			return JSON.stringify({ seq: e.seq, at: e.at, type: e.type, cache_hit: e.cache_hit, profile: 'omitted' });
		case 'ai_trace':
			return JSON.stringify({ seq: e.seq, at: e.at, type: e.type, phase: e.phase, site_name: e.site_name, model: e.model, elapsed_ms: e.elapsed_ms });
		case 'message': {
			const { detail: _d, ...rest } = e;
			return JSON.stringify(rest);
		}
		case 'site_result': {
			const { context: _c, ...rest } = e.result;
			return JSON.stringify({ seq: e.seq, at: e.at, type: e.type, result: rest });
		}
		default:
			return JSON.stringify(e);
	}
}

export function rawText(trace: RunTrace, forCopy: boolean): string {
	if (trace.raw.length === 0) return 'No events yet.';
	const head = trace.raw_dropped > 0 ? [`… ${trace.raw_dropped} earlier events not kept`] : [];
	return [...head, ...trace.raw.map((e) => eventLine(e, forCopy))].join('\n');
}

export function tabText(tab: DiagTab, s: RunState, trace: RunTrace, forCopy = false): string {
	if (tab === 'traces') return tracesText(s.traces, forCopy);
	if (tab === 'timings') return timingsText(s, trace);
	return rawText(trace, forCopy);
}

/** "Copy diagnostics": every tab, redacted, with the run's errors. */
export function diagnosticsCopy(s: RunState, trace: RunTrace, appVersion: string | null): string {
	const errors = s.activity.map((l) => `${l.level} ${l.code}: ${l.text}`);
	return [
		`sift diagnostics · app ${appVersion ?? 'unknown'} · job ${s.job_id ?? 'none'}`,
		'',
		'== Timings',
		timingsText(s, trace),
		'',
		'== Problems',
		errors.length > 0 ? errors.join('\n') : 'none',
		...(s.error ? [`run error ${s.error.code}: ${s.error.message}`] : []),
		'',
		'== Model traces',
		tracesText(s.traces, true),
		'',
		'== Raw events',
		rawText(trace, true)
	].join('\n');
}
