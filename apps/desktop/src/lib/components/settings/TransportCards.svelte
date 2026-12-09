<!--
	Transport as three radio cards (TAURI_UI_DESIGN.md 7.4): Auto
	(Recommended), Browser, Fast mode (the `http` value; amber "Can miss
	accounts" tag and the plain warning from 7.3). Native radios underneath,
	so arrow keys and screen readers work; checked = primary outline and tint,
	amber for Fast mode. Each card ends with the same mono line: accuracy ·
	speed · what it needs. Stacks under 1100px.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import type { TransportChoice } from '#lib/api/types.ts';
	import { FAST_MODE_UNDER_HEADING } from '#lib/settings.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		value: TransportChoice;
		onChange: (value: TransportChoice) => void;
		disabled?: boolean;
		/** The SettingsRow prefix: its label is domId(labelPrefix, 1). */
		labelPrefix: string;
		/** "562 MB download", from the engine's notice when it has one. */
		browserSize?: string;
		onCalibration?: () => void;
	};

	let { value, onChange, disabled = false, labelPrefix, browserSize = '562 MB', onCalibration }: Props = $props();
	const name = uniquePrefix('transport');
</script>

<div class="opts" role="radiogroup" aria-labelledby={domId(labelPrefix, 1)}>
	<label class="opt">
		<input type="radio" {name} value="auto" checked={value === 'auto'} {disabled} onchange={() => onChange('auto')} />
		<span class="opt-body">
			<span class="opt-h"><span class="i"><Icon name="sliders" /></span><b>Auto</b><Tag variant="ok" text="Recommended" /></span>
			<span class="opt-d"
				>The browser only for sites that need it, as sorted by {#if onCalibration}<button
						type="button"
						class="link"
						tabindex="-1"
						onclick={(event) => {
							event.preventDefault();
							onCalibration?.();
						}}>Calibration</button
					>{:else}Calibration{/if}. Accurate and quick.</span
			>
			<span class="kv"><span>ACCURACY <b>high</b></span><span>SPEED <b>fast</b></span><span>NEEDS <b>browser for some sites</b></span></span>
		</span>
	</label>
	<label class="opt">
		<input type="radio" {name} value="browser" checked={value === 'browser'} {disabled} onchange={() => onChange('browser')} />
		<span class="opt-body">
			<span class="opt-h"><span class="i"><Icon name="globe" /></span><b>Browser</b></span>
			<span class="opt-d">Every site in the stealth browser. Most accurate, and the slowest.</span>
			<span class="kv"><span>ACCURACY <b>highest</b></span><span>SPEED <b>slow</b></span><span>NEEDS <b>{browserSize} download</b></span></span>
		</span>
	</label>
	<label class="opt warn">
		<input type="radio" {name} value="http" checked={value === 'http'} {disabled} onchange={() => onChange('http')} />
		<span class="opt-body">
			<span class="opt-h"><span class="i"><Icon name="alert-triangle" /></span><b>Fast mode</b><Tag variant="caution" text="Can miss accounts" /></span>
			<span class="opt-d">{FAST_MODE_UNDER_HEADING}</span>
			<span class="kv"><span>ACCURACY <b>lower</b></span><span>SPEED <b>fastest</b></span><span>NEEDS <b>nothing</b></span></span>
		</span>
	</label>
</div>

<style>
	.opts {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--s-3);
		width: 100%;
	}
	.opt {
		position: relative;
		display: block;
		cursor: pointer;
		min-width: 0;
	}
	.opt input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.opt-body {
		display: flex;
		flex-direction: column;
		gap: 0.55rem;
		height: 100%;
		padding: var(--s-3) var(--s-4);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		background: var(--bg);
		transition:
			border-color var(--m-fast) var(--ease),
			background-color var(--m-fast) var(--ease);
	}
	.opt:hover .opt-body {
		border-color: color-mix(in srgb, var(--primary) 55%, var(--line-strong));
	}
	.opt input:focus-visible + .opt-body {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.opt input:checked + .opt-body {
		border-color: var(--primary);
		background: var(--tint-accent);
		box-shadow: inset 0 0 0 1px var(--primary);
	}
	.opt.warn input:checked + .opt-body {
		border-color: var(--caution);
		background: var(--tint-caution);
		box-shadow: inset 0 0 0 1px var(--caution);
	}
	.opt input:disabled + .opt-body {
		cursor: not-allowed;
		opacity: 0.7;
	}
	.opt-h {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		flex-wrap: wrap;
	}
	.opt-h b {
		font-weight: 600;
		color: var(--ink-1);
	}
	.opt-h :global(.tag) {
		margin-left: auto;
	}
	.i {
		display: inline-flex;
		color: var(--ink-2);
	}
	.opt input:checked + .opt-body .i {
		color: var(--primary);
	}
	.opt.warn input:checked + .opt-body .i {
		color: var(--caution);
	}
	.opt-d {
		color: var(--ink-2);
		font-size: var(--t-dense);
		line-height: 1.45;
	}
	.opt-d .link {
		font-size: inherit;
	}
	.kv {
		margin-top: auto;
		display: flex;
		flex-wrap: wrap;
		gap: 0.2rem 0.9rem;
		font: 400 0.6875rem / 1.5 var(--font-mono);
		letter-spacing: 0.04em;
		color: var(--ink-2);
	}
	.kv b {
		color: var(--ink-1);
		font-weight: 500;
	}
	@media (max-width: 1100px) {
		.opts {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
