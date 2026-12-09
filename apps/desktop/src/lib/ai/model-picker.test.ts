import { describe, expect, it } from 'vitest';
import type { CloudModelListing } from '../api/types';
import { SAMPLE_CLOUD_MODELS } from '../api/sample-data';
import { MAX_OPTIONS, chargesCredit, contextLabel, hasFreeFilter, listErrorText, priceLabel, visibleModels } from './model-picker';
import { RECOMMENDED_MODELS, recommendedModel } from './recommended';
import { CLOUD_PROVIDERS } from './providers';

function model(id: string, over: Partial<CloudModelListing> = {}): CloudModelListing {
	return {
		id,
		display_name: id,
		context_length: null,
		free: false,
		prompt_price_per_million: null,
		completion_price_per_million: null,
		structured_output: null,
		...over
	};
}

const OPENROUTER = SAMPLE_CLOUD_MODELS.openrouter as readonly CloudModelListing[];

describe('visibleModels', () => {
	it('keeps only free models on OpenRouter while "Free only" is on', () => {
		const shown = visibleModels(OPENROUTER, { provider: 'openrouter', query: '', freeOnly: true, recommended: null });
		expect(shown.length).toBeGreaterThan(0);
		expect(shown.every((l) => l.free)).toBe(true);
		const all = visibleModels(OPENROUTER, { provider: 'openrouter', query: '', freeOnly: false, recommended: null });
		expect(all.length).toBe(OPENROUTER.length);
	});

	it('ignores "Free only" where the provider states no prices', () => {
		const gemini = SAMPLE_CLOUD_MODELS.gemini as readonly CloudModelListing[];
		expect(hasFreeFilter('gemini')).toBe(false);
		expect(visibleModels(gemini, { provider: 'gemini', query: '', freeOnly: true, recommended: null })).toHaveLength(gemini.length);
	});

	it('searches id and name, case-insensitive, and keeps the list whole on an exact id', () => {
		const list = [model('a/llama-3:free', { display_name: 'Llama Three' }), model('b/gemma', { display_name: 'Gemma' })];
		const opts = { provider: 'groq', freeOnly: false, recommended: null };
		expect(visibleModels(list, { ...opts, query: 'LLAMA' }).map((l) => l.id)).toEqual(['a/llama-3:free']);
		expect(visibleModels(list, { ...opts, query: 'gemma' }).map((l) => l.id)).toEqual(['b/gemma']);
		expect(visibleModels(list, { ...opts, query: 'nothing' })).toEqual([]);
		// The field holds the current choice: every option stays reachable.
		expect(visibleModels(list, { ...opts, query: 'b/gemma' })).toHaveLength(2);
	});

	it('puts the recommended model first, then sorts by name', () => {
		const list = [model('z', { display_name: 'Zed' }), model('m', { display_name: 'Mid' }), model('a', { display_name: 'Alpha' })];
		expect(visibleModels(list, { provider: 'openai', query: '', freeOnly: false, recommended: 'm' }).map((l) => l.id)).toEqual([
			'm',
			'a',
			'z'
		]);
	});

	it('draws a bounded number of options', () => {
		expect(MAX_OPTIONS).toBeGreaterThan(10);
	});
});

describe('labels', () => {
	it('shows a price per million tokens, Free on evidence only, and nothing when unpriced', () => {
		expect(priceLabel(model('x', { prompt_price_per_million: 0.15, completion_price_per_million: 0.6 }))).toBe(
			'$0.15 in / $0.60 out per 1M tokens'
		);
		expect(priceLabel(model('x:free', { free: true, prompt_price_per_million: 0, completion_price_per_million: 0 }))).toBe('Free');
		expect(priceLabel(model('gpt-4o-mini'))).toBeNull();
		expect(priceLabel(model('x', { prompt_price_per_million: 0.001, completion_price_per_million: null }))).toBe(
			'$0.0010 in / ? out per 1M tokens'
		);
		expect(contextLabel(model('x', { context_length: 65536 }))).toBe('66k context');
		expect(contextLabel(model('x'))).toBeNull();
	});
});

describe('chargesCredit', () => {
	it('warns for a paid OpenRouter model, listed or typed', () => {
		expect(chargesCredit('openrouter', 'openai/gpt-4o-mini', OPENROUTER)).toBe(true);
		expect(chargesCredit('openrouter', 'meta-llama/llama-3.3-70b-instruct:free', OPENROUTER)).toBe(false);
		// Not in the list: the `:free` suffix decides.
		expect(chargesCredit('openrouter', 'someone/new-model', null)).toBe(true);
		expect(chargesCredit('openrouter', 'someone/new-model:free', null)).toBe(false);
		expect(chargesCredit('openrouter', '  ', OPENROUTER)).toBe(false);
		// Other providers bill their own way; no OpenRouter warning there.
		expect(chargesCredit('openai', 'gpt-4o-mini', null)).toBe(false);
	});
});

describe('recommendedModel', () => {
	it('has a (possibly empty) curated list for every provider', () => {
		for (const p of CLOUD_PROVIDERS) expect(RECOMMENDED_MODELS[p.id], p.id).toBeDefined();
	});

	it('never recommends an id the provider did not list', () => {
		expect(recommendedModel('openai', [model('something-else')])).toBeNull();
		expect(recommendedModel('openai', [])).toBeNull();
		expect(recommendedModel('openai', null)).toBeNull();
		expect(recommendedModel('openai_compatible', [model('gpt-4o-mini')])).toBeNull();
		expect(recommendedModel('unknown', [model('gpt-4o-mini')])).toBeNull();
	});

	it('takes the first curated id that is present', () => {
		expect(recommendedModel('openai', [model('gpt-4.1-nano'), model('gpt-4o-mini')])).toBe('gpt-4o-mini');
		expect(recommendedModel('gemini', SAMPLE_CLOUD_MODELS.gemini as CloudModelListing[])).toBe('gemini-2.5-flash');
	});

	it('prefers a free OpenRouter model that states structured output', () => {
		const first = RECOMMENDED_MODELS.openrouter![0]!;
		const second = RECOMMENDED_MODELS.openrouter![1]!;
		const list = [
			model(first, { free: true, structured_output: false }),
			model(second, { free: true, structured_output: true })
		];
		expect(recommendedModel('openrouter', list)).toBe(second);
		// None states it: the first curated free one.
		expect(recommendedModel('openrouter', [model(first, { free: true }), model(second, { free: true })])).toBe(first);
		// A curated id listed as paid is never the OpenRouter recommendation.
		expect(recommendedModel('openrouter', [model(first, { free: false })])).toBeNull();
		expect(recommendedModel('openrouter', OPENROUTER)).toBe('meta-llama/llama-3.3-70b-instruct:free');
	});
});

describe('listErrorText', () => {
	it('is one short sentence per cause, never the provider text', () => {
		expect(listErrorText('ai_consent_required')).toBe('The list loads from this address after you agree to use it.');
		expect(listErrorText('ai_key_rejected')).toBe('The provider refused the stored key.');
		expect(listErrorText('internal')).toBe('The provider did not send a model list.');
		for (const code of ['ai_key_missing', 'ai_endpoint_unreachable', 'ai_rate_limited', 'invalid_input'] as const) {
			expect(listErrorText(code).length).toBeLessThan(70);
			expect(listErrorText(code)).not.toMatch(/type the model/i);
		}
	});
});
