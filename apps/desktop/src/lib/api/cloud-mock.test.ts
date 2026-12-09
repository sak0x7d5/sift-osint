// The browser mock's hosted-provider answers match the engine's rules: the
// model list needs a stored key and goes only to the provider's own address
// or an agreed endpoint; the quota is "unknown" except for OpenRouter.

import { beforeEach, describe, expect, it } from 'vitest';
import * as client from './client';
import { resetMockCloud, resetMockSettings } from './mock';
import type { AppError } from './types';

async function rejection(promise: Promise<unknown>): Promise<AppError> {
	try {
		await promise;
	} catch (error) {
		return error as AppError;
	}
	throw new Error('expected a rejection');
}

beforeEach(() => {
	resetMockSettings();
	resetMockCloud();
});

describe('list_cloud_models (mock)', () => {
	it('lists free and paid OpenRouter models with prices', async () => {
		const list = await client.listCloudModels('openrouter', 'https://openrouter.ai/api/v1/');
		expect(list.some((l) => l.free)).toBe(true);
		const paid = list.find((l) => !l.free);
		expect(paid?.prompt_price_per_million).toBeGreaterThan(0);
		expect(list.filter((l) => l.free).every((l) => l.id.endsWith(':free'))).toBe(true);
	});

	it('claims nothing is free for a provider that states no prices', async () => {
		const list = await client.listCloudModels('gemini', 'https://generativelanguage.googleapis.com/v1beta/openai');
		expect(list.length).toBeGreaterThan(0);
		expect(list.every((l) => !l.free && l.prompt_price_per_million === null)).toBe(true);
	});

	it('answers with the engine’s error codes', async () => {
		expect((await rejection(client.listCloudModels('anthropic', 'https://api.anthropic.com/v1'))).code).toBe('ai_key_missing');
		expect((await rejection(client.listCloudModels('openai', 'https://api.openai.com/v1'))).code).toBe('ai_endpoint_unreachable');
		expect((await rejection(client.listCloudModels('llamacpp', 'http://127.0.0.1:8080'))).code).toBe('invalid_input');
		// A stored key never goes to an address nobody agreed to.
		const elsewhere = 'https://proxy.example/v1';
		expect((await rejection(client.listCloudModels('openrouter', elsewhere))).code).toBe('ai_consent_required');
		await client.grantCloudConsent('openrouter', elsewhere);
		expect((await client.listCloudModels('openrouter', elsewhere)).length).toBeGreaterThan(0);
	});

	it('reports the sample keys as stored, never as keys', async () => {
		const state = await client.cloudState('openrouter', 'https://openrouter.ai/api/v1');
		expect(state).toEqual({ provider: 'openrouter', base_url: 'https://openrouter.ai/api/v1', has_key: true, consented: false });
		expect((await client.cloudState('anthropic', 'https://api.anthropic.com/v1')).has_key).toBe(false);
	});
});

describe('cloud_quota (mock)', () => {
	it('is unknown unless an OpenRouter model is configured', async () => {
		expect(await client.cloudQuota()).toEqual({ kind: 'unknown' });
		await client.aiSave({ provider: 'groq', model: 'llama-3.3-70b-versatile', base_url: 'https://api.groq.com/openai/v1' });
		expect(await client.cloudQuota()).toEqual({ kind: 'unknown' });
	});

	it('is paid for a paid OpenRouter model and counts free requests for a :free one', async () => {
		await client.aiSave({ provider: 'openrouter', model: 'openai/gpt-4o-mini', base_url: 'https://openrouter.ai/api/v1' });
		expect(await client.cloudQuota()).toEqual({ kind: 'paid' });
		await client.aiSave({ provider: 'openrouter', model: 'meta-llama/llama-3.3-70b-instruct:free', base_url: 'https://openrouter.ai/api/v1' });
		const quota = await client.cloudQuota();
		expect(quota).toMatchObject({ kind: 'daily_free', used: 13, limit: 50, remaining: 37 });
		if (quota.kind !== 'daily_free') throw new Error('daily_free');
		expect(quota.resets_at).toMatch(/^\d{4}-\d\d-\d\dT00:00:00Z$/);
		expect(Date.parse(quota.resets_at)).toBeGreaterThan(Date.now());
	});

	it('asks nobody at an endpoint without consent, or without a key, as the engine does', async () => {
		const elsewhere = 'https://proxy.example/v1';
		await client.aiSave({ provider: 'openrouter', model: 'x/y:free', base_url: elsewhere });
		expect(await client.cloudQuota()).toMatchObject({ kind: 'unknown' });
		await client.grantCloudConsent('openrouter', elsewhere);
		expect(await client.cloudQuota()).toMatchObject({ kind: 'daily_free' });
		await client.deleteApiKey('openrouter');
		expect(await client.cloudQuota()).toMatchObject({ kind: 'unknown' });
		// A paid model needs no answer from the provider.
		await client.aiSave({ provider: 'openrouter', model: 'openai/gpt-4o-mini', base_url: elsewhere });
		expect(await client.cloudQuota()).toEqual({ kind: 'paid' });
	});
});
