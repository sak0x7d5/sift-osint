<!--
  How sift works, in the three steps a person takes, with the marks they will
  meet on the way. Shown at the end of the first run and opened again from the
  rail or the palette. The marks are the real components, so this cannot
  describe a look the app no longer has.
-->
<script lang="ts">
	import ConfidenceMark from './ui/ConfidenceMark.svelte';
	import StatusChip from './ui/StatusChip.svelte';
</script>

<ol class="how">
	<li>
		<h3>Scan a username</h3>
		<p>sift asks hundreds of sites whether the username exists there.</p>
		<dl>
			<dt><StatusChip kind="found" /></dt>
			<dd>The site has this username.</dd>
			<dt><StatusChip kind="inconclusive" /></dt>
			<dd>The site gave no clear answer. This is not a no.</dd>
		</dl>
	</li>
	<li>
		<h3>Say what you already know</h3>
		<p>
			Strangers can share a username. Give one thing you are sure of, such as a full name or an email, and sift checks every account against it. This
			step needs an AI model; scans work without one.
		</p>
	</li>
	<li>
		<h3>Read the profile</h3>
		<p>Every fact names the page it came from. Open the page before you rely on it.</p>
		<dl>
			<dt><ConfidenceMark level="confident" /></dt>
			<dd>The account matches what you know.</dd>
			<dt><ConfidenceMark level="unsure" /></dt>
			<dd>The account may belong to someone else.</dd>
			<dt><ConfidenceMark level="unchecked" /></dt>
			<dd>You gave nothing to check against.</dd>
		</dl>
	</li>
</ol>

<style>
	.how {
		counter-reset: step;
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
	}
	li {
		counter-increment: step;
		position: relative;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		padding-left: 2.25rem;
	}
	li::before {
		content: counter(step);
		position: absolute;
		left: 0;
		top: 0;
		font: 500 var(--t-title) / 1.25 var(--font-mono);
		color: var(--primary);
	}
	h3 {
		margin: 0;
		font: 600 var(--t-title) / 1.25 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-1);
	}
	p {
		margin: 0;
		max-width: 60ch;
		color: var(--ink-2);
	}
	dl {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--s-2) var(--s-4);
		align-items: center;
		margin: 0;
	}
	dd {
		margin: 0;
		color: var(--ink-2);
	}
</style>
