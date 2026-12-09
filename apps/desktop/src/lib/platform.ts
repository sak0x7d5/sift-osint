// The one platform question the UI asks: is the "command" modifier Cmd
// (macOS) or Ctrl? In a WKWebView text field Ctrl+K is the native "delete to
// end of line", so the palette is Cmd+K there (TAURI_UI_DESIGN.md 6).

export function isMac(): boolean {
	if (typeof navigator === 'undefined') return false;
	return /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
}

/** True when the event carries the platform's command modifier and no other. */
export function hasModKey(event: KeyboardEvent, mac = isMac()): boolean {
	if (event.altKey || event.shiftKey) return false;
	return mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
}
