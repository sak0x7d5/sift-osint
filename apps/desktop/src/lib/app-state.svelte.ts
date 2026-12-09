// App-wide state: `app_status` and the settings. One module-level instance,
// so every screen reads the same values and none has to fetch its own.

import { appStatus, dataSource, getSettings, toAppError } from './api/client';
import type { AppError, AppStatus, SettingsView } from './api/types';
import { applyDensity } from './components/settings/session.svelte';
import { applyTheme, forgetPaintTheme, type ThemeName } from './themes';

/** Apply the settings' theme. The paint cache is written only when the
 * settings come from the engine and so survive a restart; with sample
 * settings it is cleared, so a cached name never fights the applied theme on
 * the next start. */
function applySettingsTheme(view: SettingsView): ThemeName {
	applyDensity(view.values.output.density);
	const persists = dataSource('get_settings') === 'engine';
	const theme = applyTheme(view.values.output.theme, { remember: persists });
	if (!persists) forgetPaintTheme();
	return theme;
}

class AppState {
	status: AppStatus | null = $state(null);
	statusError: AppError | null = $state(null);
	settings: SettingsView | null = $state(null);
	/** The theme in the saved settings; previews never change this. */
	savedTheme: ThemeName = $state('sift');

	async refreshStatus(): Promise<void> {
		try {
			this.status = await appStatus();
			this.statusError = null;
		} catch (error) {
			this.statusError = toAppError(error);
		}
	}

	async refreshSettings(): Promise<void> {
		try {
			this.settings = await getSettings();
			this.savedTheme = applySettingsTheme(this.settings);
		} catch {
			// Unreadable settings: keep the painted theme; Settings says why.
		}
	}

	setSettings(view: SettingsView): void {
		this.settings = view;
		this.savedTheme = applySettingsTheme(view);
	}
}

export const app = new AppState();
