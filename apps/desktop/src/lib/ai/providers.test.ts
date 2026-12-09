import { describe, expect, it } from 'vitest';
import { CLOUD_PROVIDERS, configuredModelKey, consentSentence, endpointHost, providerLabel } from './providers';

describe('hosted providers', () => {
	it('lists the engine presets once each', () => {
		const ids = CLOUD_PROVIDERS.map((p) => p.id);
		expect(ids).toEqual(['gemini', 'openai', 'openrouter', 'groq', 'anthropic', 'openai_compatible']);
		expect(new Set(ids).size).toBe(ids.length);
		expect(CLOUD_PROVIDERS.find((p) => p.id === 'openai_compatible')?.keyRequired).toBe(false);
	});

	it('names the recipient and its host in the consent sentence', () => {
		expect(consentSentence('openai', 'https://api.openai.com/v1')).toBe(
			'Profile content from scanned pages will be sent to OpenAI (api.openai.com).'
		);
		expect(consentSentence('openai_compatible', 'http://10.0.0.5:8000/v1')).toBe(
			'Profile content from scanned pages will be sent to OpenAI-compatible endpoint (10.0.0.5:8000).'
		);
	});

	it('never throws on odd input', () => {
		expect(endpointHost('not a url')).toBe('not a url');
		expect(providerLabel('someday')).toBe('someday');
	});

	it('compares stored extractions with the key they were stored under', () => {
		expect(configuredModelKey({ configured: true, is_cloud: false, model: 'qwen3.gguf' })).toBe('qwen3.gguf');
		expect(configuredModelKey({ configured: true, is_cloud: true, provider: 'gemini', model: 'models/gemini-2.5-flash' })).toBe(
			'gemini:gemini-2.5-flash'
		);
		expect(configuredModelKey({ configured: false, is_cloud: false })).toBeUndefined();
	});
});
