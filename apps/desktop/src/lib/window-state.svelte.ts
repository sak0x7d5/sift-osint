// The window behind the page's own title bar (shell/TitleBar.svelte): its
// state as the engine last said it. In a browser tab nothing is ever said, so
// `own_bar` stays false and the bar shows no window buttons.

import { dataSource, watchWindow } from '#lib/api/client.ts';
import type { WindowState } from '#lib/api/types.ts';

export const NO_WINDOW: WindowState = { own_bar: false, maximized: false, focused: true, maximize_button: 'away' };

class AppWindow {
	state = $state<WindowState>(NO_WINDOW);

	/** Once, from the layout. */
	watch(): void {
		if (dataSource('watch_window') !== 'engine') return;
		watchWindow((state) => (this.state = state)).catch(() => undefined);
	}
}

export const appWindow = new AppWindow();
