import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppStatus, SettingsView, UpdateCheck } from './api/types';

const engine = vi.hoisted(() => ({
	source: 'engine',
	checkUpdate: vi.fn<(manual: boolean) => Promise<UpdateCheck>>(),
	openExternal: vi.fn<(url: string) => Promise<void>>()
}));
vi.mock('./api/client.ts', async (original) => ({
	...(await original<typeof import('./api/client')>()),
	dataSource: () => engine.source,
	checkUpdate: engine.checkUpdate,
	openExternal: engine.openExternal
}));

import { app } from './app-state.svelte.ts';
import { toasts } from './components/toasts.svelte.ts';
import STATUS from './api/fixtures/app_status.json';
import SETTINGS from './api/fixtures/get_settings.json';
import { updates } from './updates.svelte.ts';

const PAGE = 'https://github.com/sak0x7d5/sift-osint/releases/tag/v0.4.0';
const LATER: UpdateCheck = { available: true, current: '0.3.0', latest: '0.4.0', notes_url: PAGE };
const SAME: UpdateCheck = { available: false, current: '0.3.0' };

function setting(on: boolean) {
	const view = structuredClone(SETTINGS) as unknown as SettingsView;
	view.values.update.check_on_startup = on;
	app.settings = view;
}

beforeEach(() => {
	vi.clearAllMocks();
	engine.source = 'engine';
	app.status = structuredClone(STATUS) as unknown as AppStatus;
	setting(true);
	updates.found = null;
	updates.open = false;
	toasts.items = [];
});

describe('the start-up check', () => {
	it('asks nothing while it is off, or in a plain browser', async () => {
		setting(false);
		await updates.checkOnStart();
		setting(true);
		engine.source = 'sample';
		await updates.checkOnStart();
		expect(engine.checkUpdate).not.toHaveBeenCalled();
	});

	it('says so without opening the dialog', async () => {
		engine.checkUpdate.mockResolvedValue(LATER);
		await updates.checkOnStart();
		expect(engine.checkUpdate).toHaveBeenCalledWith(false);
		expect(updates.found?.latest).toBe('0.4.0');
		expect(updates.open).toBe(false);
		toasts.act(toasts.items[0]!.id);
		expect(updates.open).toBe(true);
	});

	it('is silent when there is nothing new and when it fails', async () => {
		engine.checkUpdate.mockResolvedValueOnce(SAME);
		await updates.checkOnStart();
		engine.checkUpdate.mockRejectedValueOnce({ code: 'update_failed', message: 'no network' });
		await updates.checkOnStart();
		expect(updates.found).toBeNull();
		expect(toasts.items).toEqual([]);
	});
});

describe('the button', () => {
	it('opens the dialog, and the download page from there', async () => {
		engine.checkUpdate.mockResolvedValue(LATER);
		await updates.checkNow();
		expect(engine.checkUpdate).toHaveBeenCalledWith(true);
		expect(updates.open).toBe(true);
		engine.openExternal.mockResolvedValue(undefined);
		await updates.download();
		expect(engine.openExternal).toHaveBeenCalledWith(PAGE);
		expect(updates.open).toBe(false);
	});

	it('answers when there is nothing new and when it fails', async () => {
		engine.checkUpdate.mockResolvedValueOnce(SAME);
		await updates.checkNow();
		engine.checkUpdate.mockRejectedValueOnce({ code: 'update_failed', message: 'no network' });
		await updates.checkNow();
		expect(toasts.items.map((t) => t.level)).toEqual(['success', 'error']);
		expect(updates.checking).toBe(false);
	});
});
