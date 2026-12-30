<!--
	Transport as three radio cards (TAURI_UI_DESIGN.md 7.4): Auto
	(Recommended), Browser, Fast mode (the `http` value; amber "Can miss
	accounts" tag and the plain warning from 7.3). The cards are
	OptionCard, as for where the AI runs. Each ends with the same mono line:
	accuracy · speed · what it needs.
-->
<script lang="ts">
	import OptionCard from './OptionCard.svelte';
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

<div class="option-cards" role="radiogroup" aria-labelledby={domId(labelPrefix, 1)}>
	<OptionCard
		{name}
		value="auto"
		checked={value === 'auto'}
		{disabled}
		icon="sliders"
		title="Auto"
		facts={[
			{ key: 'ACCURACY', value: 'high' },
			{ key: 'SPEED', value: 'fast' },
			{ key: 'NEEDS', value: 'browser for some sites' }
		]}
		onChoose={() => onChange('auto')}
	>
		{#snippet tag()}<Tag variant="ok" text="Recommended" />{/snippet}
		The browser only for sites that need it, as sorted by {#if onCalibration}<button
				type="button"
				class="link"
				tabindex="-1"
				onclick={(event) => {
					event.preventDefault();
					onCalibration?.();
				}}>Calibration</button
			>{:else}Calibration{/if}. Accurate and quick.
	</OptionCard>
	<OptionCard
		{name}
		value="browser"
		checked={value === 'browser'}
		{disabled}
		icon="globe"
		title="Browser"
		facts={[
			{ key: 'ACCURACY', value: 'highest' },
			{ key: 'SPEED', value: 'slow' },
			{ key: 'NEEDS', value: `${browserSize} download` }
		]}
		onChoose={() => onChange('browser')}
	>
		Every site in the stealth browser. Most accurate, and the slowest.
	</OptionCard>
	<OptionCard
		{name}
		value="http"
		checked={value === 'http'}
		{disabled}
		caution
		icon="alert-triangle"
		title="Fast mode"
		facts={[
			{ key: 'ACCURACY', value: 'lower' },
			{ key: 'SPEED', value: 'fastest' },
			{ key: 'NEEDS', value: 'nothing' }
		]}
		onChoose={() => onChange('http')}
	>
		{#snippet tag()}<Tag variant="caution" text="Can miss accounts" />{/snippet}
		{FAST_MODE_UNDER_HEADING}
	</OptionCard>
</div>
