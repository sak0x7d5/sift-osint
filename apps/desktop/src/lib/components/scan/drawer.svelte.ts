// Whether the Scan screen's diagnostics drawer is open ("Show diagnostics").
// Module-level, so the command palette can open it from anywhere later
// (`diagnosticsDrawer.show()`, then go to /scan), and so it survives moving
// between screens like the run does. Its first value is the saved "Show
// diagnostics by default" setting, read once by the Scan screen.

class DiagnosticsDrawerState {
	open = $state(false);
	#seeded = false;

	/** Take the saved default once per window, never again. */
	seed(value: boolean): void {
		if (this.#seeded) return;
		this.#seeded = true;
		this.open = value;
	}

	show(): void {
		this.#seeded = true;
		this.open = true;
	}

	close(): void {
		this.open = false;
	}
}

export const diagnosticsDrawer = new DiagnosticsDrawerState();
