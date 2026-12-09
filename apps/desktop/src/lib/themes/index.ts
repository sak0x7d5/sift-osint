// The ten themes, in the order the settings row steps through them
// (THEME_CHOICES in sift_osint/ai_config.py). Each one is a token file beside
// this module; all ten are imported once by the root layout.
import './sift.css';
import './amoled.css';
import './amoled-violet.css';
import './amoled-mono.css';
import './nord.css';
import './tokyo-night.css';
import './dracula.css';
import './catppuccin-mocha.css';
import './gruvbox.css';
import './solarized-light.css';

export const THEMES = [
	'sift',
	'amoled',
	'amoled-violet',
	'amoled-mono',
	'nord',
	'tokyo-night',
	'dracula',
	'catppuccin-mocha',
	'gruvbox',
	'solarized-light'
] as const;

export type ThemeName = (typeof THEMES)[number];

export const DEFAULT_THEME: ThemeName = 'sift';

/** Paint-only cache key, read by static/theme-boot.js to set the theme before
 * the first frame. It is written only when the theme came from settings that
 * really persist (the engine's `get_settings`). This build has no native
 * `get_settings` yet -- settings are sample data, and a theme change lasts
 * until the app closes -- so the cache is cleared instead of written: a
 * leftover name would paint one theme at start and then be replaced by the
 * sample settings' theme, a visible flash from one theme to another. */
export const THEME_CACHE_KEY = 'sift.paint-theme';

/** Drop the paint cache, so the next start paints the default theme. */
export function forgetPaintTheme(): void {
	try {
		localStorage.removeItem(THEME_CACHE_KEY);
	} catch {
		// Storage can be unavailable; then there is nothing cached either.
	}
}

/** An unknown name falls back to `sift`; the legacy `sherlock` maps to `sift`.
 * Never throws: a theme is a display concern and must not stop the app. */
export function resolveTheme(name: unknown): ThemeName {
	if (typeof name !== 'string') return DEFAULT_THEME;
	if (name === 'sherlock') return DEFAULT_THEME;
	return (THEMES as readonly string[]).includes(name) ? (name as ThemeName) : DEFAULT_THEME;
}

/** Apply a theme to the document now (live preview uses this too). */
export function applyTheme(name: unknown, { remember = true }: { remember?: boolean } = {}): ThemeName {
	const theme = resolveTheme(name);
	if (typeof document !== 'undefined') {
		document.documentElement.dataset.theme = theme;
	}
	if (remember) {
		try {
			localStorage.setItem(THEME_CACHE_KEY, theme);
		} catch {
			// Storage can be unavailable; the cache is only a paint hint.
		}
	}
	return theme;
}
