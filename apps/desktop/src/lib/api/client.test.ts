import { beforeEach, describe, expect, it } from 'vitest';
import * as client from './client';
import { resetMockSettings } from './mock';
import type { AppError } from './types';

async function rejection(promise: Promise<unknown>): Promise<AppError> {
	try {
		await promise;
	} catch (error) {
		return error as AppError;
	}
	throw new Error('expected a rejection');
}

beforeEach(() => resetMockSettings());

describe('client outside Tauri (mock)', () => {
	it('answers from fixtures and labels the data as sample', async () => {
		expect(client.dataSource('app_status')).toBe('sample');
		const status = await client.appStatus();
		expect(status.capabilities.scan).toBe(false);
		expect((await client.listUsernames()).length).toBeGreaterThan(0);
	});

	it('rejects scan commands with not_available_yet', async () => {
		const e = await rejection(client.planScan('someone', false));
		expect(e.code).toBe('not_available_yet');
		const s = await rejection(
			client.startScan({ username: 'x', mode: 'resume', analyse: false, anchors: [], force_synthesis: false, diagnostics: false }, () => undefined)
		);
		expect(s.code).toBe('not_available_yet');
	});

	it('refuses non-http(s) links before anything else', async () => {
		expect((await rejection(client.openExternal('javascript:alert(1)'))).code).toBe('invalid_input');
		expect((await rejection(client.openExternal('https://example.com'))).code).toBe('not_available_yet');
	});

	it('saves a theme by merging, and null resets to the default', async () => {
		const saved = await client.saveSettings({ 'output.theme': 'nord' });
		expect(saved.values.output.theme).toBe('nord');
		expect(saved.values.scan.concurrency).toBe(30);
		const reset = await client.saveSettings({ 'output.theme': null });
		expect(reset.values.output.theme).toBe('sift');
		expect((await rejection(client.saveSettings({ 'no.such': 1 }))).code).toBe('invalid_input');
	});

	it('turns anything thrown into an AppError', () => {
		expect(client.toAppError('command not allowed').code).toBe('internal');
		expect(client.toAppError({ code: 'busy', message: 'b' })).toEqual({ code: 'busy', message: 'b' });
	});
});
