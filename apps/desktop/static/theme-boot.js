// Runs render-blocking from <head>, before the first frame, so the window never
// flashes the wrong theme. A same-origin file because the CSP forbids inline
// scripts (`script-src 'self'`).
//
// It reads a PAINT-ONLY copy of the theme name; the root layout then applies
// the theme from the settings. In this build the settings are sample data,
// even inside the desktop window (there is no native get_settings yet), so a
// theme change lasts only until the app closes, and the layout clears this
// copy rather than writing it: every start paints the default, which is also
// the sample settings' theme, so nothing flashes. Reading and saving real
// settings (`output.theme` in config.toml) arrives with the next milestone;
// from then on the layout writes this copy whenever it applies the theme.
// Must stay in step with resolveTheme() in src/lib/themes/index.ts.
(function () {
	var known = [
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
	];
	var name = 'sift';
	try {
		var cached = window.localStorage.getItem('sift.paint-theme');
		if (cached && known.indexOf(cached) !== -1) name = cached;
	} catch (e) {
		// No storage: paint the default.
	}
	document.documentElement.setAttribute('data-theme', name);
})();
