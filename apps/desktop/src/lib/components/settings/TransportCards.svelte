<!--
	Transport as three radio cards (TAURI_UI_DESIGN.md 7.4): Auto
	(Recommended), Browser, Fast mode (the `http` value; amber "Can miss
	accounts" tag). The cards are
	OptionCard, as for where the AI runs.
-->
<script lang="ts">
	import OptionCard from './OptionCard.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import type { TransportChoice } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		value: TransportChoice;
		onChange: (value: TransportChoice) => void;
		disabled?: boolean;
		/** The SettingsRow prefix: its label is domId(labelPrefix, 1). */
		labelPrefix: string;
	};

	let { value, onChange, disabled = false, labelPrefix }: Props = $props();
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
		onChoose={() => onChange('auto')}
	>
		{#snippet tag()}<Tag variant="ok" text="Recommended" />{/snippet}
		Uses the browser only for sites that need it.
	</OptionCard>
	<OptionCard
		{name}
		value="browser"
		checked={value === 'browser'}
		{disabled}
		icon="globe"
		title="Browser"
		onChoose={() => onChange('browser')}
	>
		Opens every site in the browser. Slower.
	</OptionCard>
	<OptionCard
		{name}
		value="http"
		checked={value === 'http'}
		{disabled}
		caution
		icon="alert-triangle"
		title="Fast mode"
		onChoose={() => onChange('http')}
	>
		{#snippet tag()}<Tag variant="caution" text="Can miss accounts" />{/snippet}
		Never uses the browser.
	</OptionCard>
</div>
