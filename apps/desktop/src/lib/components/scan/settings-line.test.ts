import { describe, expect, it } from 'vitest';
import type { SettingsView } from '#lib/api/types.ts';
import { settingsLine } from './scan';

const usual = { transport: 'auto', concurrency: 30, timeout: 60, nsfw: false, proxy: null };
const view = (scan: object = {}) => ({ values: { scan: { ...usual, ...scan } }, defaults: { scan: usual } }) as unknown as SettingsView;

describe('settingsLine', () => {
	it('is empty when everything is as usual, and null when nothing is known', () => {
		expect(settingsLine(view(), 'a-model', false)).toEqual([]);
		expect(settingsLine(null, 'a-model', true)).toBeNull();
	});

	it('names what was changed, and the model only when it reads the pages', () => {
		expect(settingsLine(view({ timeout: 30, nsfw: true }), 'a-model', true)).toEqual([
			{ key: 'Timeout', value: '30 s' },
			{ key: 'NSFW', value: 'on' },
			{ key: 'Model', value: 'a-model' }
		]);
	});
});
