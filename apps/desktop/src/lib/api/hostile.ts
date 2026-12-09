// Hostile strings: what scanned pages, model output and usernames can contain
// (markup, scripts, javascript: URLs, RTL overrides, huge values). Every table
// and the profile view must show these
// as plain text. Used by the mock data, the recorded scan fixture's spirit, and
// the hostile-strings test.

export const HOSTILE = {
	imgOnerror: '<img src=x onerror=alert(1)>',
	script: '<script>alert("xss")</script>',
	bracketMarkup: '[bold]x[/bold] [context]',
	javascriptUrl: 'javascript:alert(1)',
	// U+202E RIGHT-TO-LEFT OVERRIDE, then U+2066/U+2069 isolates.
	rtlOverride: 'user‮gnp.exe⁦x⁩',
	long: 'A'.repeat(50_000)
} as const;

export const HOSTILE_LIST: readonly string[] = Object.values(HOSTILE);
