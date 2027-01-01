// Which shell overlay is open: the command palette (Ctrl+K / Cmd+K, the rail's
// search button), the key help sheet (?) or "How sift works". One module-level instance, so the
// rail, the layout's keys and any screen open the same overlay. Opening one
// closes the other. `palette.show()` is the seam any screen uses; the
// layout renders CommandPalette.svelte (its commands: src/lib/palette.ts).

type Overlay = 'palette' | 'keys' | 'how' | null;

class Overlays {
	open: Overlay = $state(null);

	show(which: Exclude<Overlay, null>): void {
		this.open = which;
	}

	toggle(which: Exclude<Overlay, null>): void {
		this.open = this.open === which ? null : which;
	}

	close(): void {
		this.open = null;
	}
}

export const overlays = new Overlays();

/** The palette's own handle, for callers that only open it. */
export const palette = {
	show: () => overlays.show('palette'),
	toggle: () => overlays.toggle('palette'),
	close: () => overlays.close()
};
