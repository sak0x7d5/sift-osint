import { describe, expect, it } from 'vitest';
import { CLASS_VOCABULARY, cls, type ClassName } from '#lib/dom.ts';
import domSource from '../dom.ts?raw';
import mockSource from '../api/mock.ts?raw';
import { importedBaseNames, isExempt, lintScript, lintSource, lintSvelte, unwalkedPaths } from './lint-rules';
import appHtml from '../../app.html?raw';

/** Rule ids for a component. */
const rules = (source: string) => lintSvelte('x.svelte', source).map((f) => f.rule);
/** Rule ids for a TypeScript module. */
const ts = (source: string) => lintScript('x.ts', source).map((f) => f.rule);

describe('template rules', () => {
	it('fails on {@html}', () => {
		expect(rules('<script>let v = "";</script><p>{@html v}</p>')).toContain('no-html-tag');
		expect(rules('{#if true}<div>{@html "<b>x</b>"}</div>{/if}')).toContain('no-html-tag');
	});

	it('fails on dynamic href / src / style and style: directives', () => {
		expect(rules('<a href={u}>x</a>')).toContain('no-dynamic-url-or-style');
		expect(rules('<a href="https://x/{u}">x</a>')).toContain('no-dynamic-url-or-style');
		expect(rules('<img src={u} alt="" />')).toContain('no-dynamic-url-or-style');
		expect(rules('<div style="color: {c}"></div>')).toContain('no-dynamic-url-or-style');
		expect(rules('<div style:color={c}></div>')).toContain('no-dynamic-style');
		expect(rules('<div {...props}></div>')).toContain('no-spread');
		expect(rules('<button onclick="alert(1)">x</button>')).toContain('no-inline-handler');
		expect(rules('<a ping={u}>x</a>')).toContain('no-dynamic-url-or-style');
	});

	it('allows static attributes, Svelte handlers and plain interpolation', () => {
		expect(rules('<a href="https://example.com">x</a><a href="/scan">Scan</a><p class="x" title={t}>{value}</p>')).toEqual([]);
		expect(rules('<script>function go() {}</script><button onclick={go}>x</button>')).toEqual([]);
	});

	it('fails on a static script URL', () => {
		expect(rules('<a href="javascript:alert(1)">x</a>')).toContain('no-script-url');
		expect(rules('<a href=" java\tscript:alert(1)">x</a>')).toContain('no-script-url');
		expect(rules('<a href="https://example.com/javascript">x</a>')).toEqual([]);
	});

	it('fails on dynamic class and id unless built by cls() / domId()', () => {
		expect(rules('<p class={name}>x</p>')).toContain('no-dynamic-class');
		expect(rules('<p class="a {name}">x</p>')).toContain('no-dynamic-class');
		expect(rules('<p class={[a, b]}>x</p>')).toContain('no-dynamic-class');
		expect(rules('<p id={name}>x</p>')).toContain('no-dynamic-id');
		expect(rules('<p class={cls(c)} id={domId(p, 1)} class:on={x}>x</p>')).toEqual([]);
	});

	it('cls() is not an escape hatch: only the fixed vocabulary gets through', () => {
		for (const name of CLASS_VOCABULARY) expect(cls(name)).toBe(name);
		expect(cls(undefined)).toBeUndefined();
		for (const raw of ['x" onclick="alert(1)', 'c-site evil', 'C-SITE', '', 'selected']) {
			expect(cls(raw as ClassName)).toBeUndefined();
		}
	});

	it('fails on bind:innerHTML / bind:outerHTML, allows bind:textContent', () => {
		expect(rules('<div contenteditable bind:innerHTML={x}></div>')).toContain('no-markup-binding');
		expect(rules('<div contenteditable bind:outerHTML={x}></div>')).toContain('no-markup-binding');
		expect(rules('<div contenteditable bind:textContent={x}></div>')).toEqual([]);
	});

	it('fails on a dynamic <meta> / <link>, allows static ones', () => {
		expect(rules('<svelte:head><meta http-equiv="refresh" content={u} /></svelte:head>')).toContain('no-dynamic-meta');
		expect(rules('<meta http-equiv={h} content="0" />')).toContain('no-dynamic-meta');
		expect(rules('<meta name="color-scheme" content="dark light" />')).toEqual([]);
	});

	// Defect C
	it('C: SVG animation attributes are URL sinks', () => {
		expect(rules('<svg><set attributeName="href" to={u} /></svg>')).toContain('no-dynamic-url-or-style');
		expect(rules('<svg><animate attributeName="href" values={u} /></svg>')).toContain('no-dynamic-url-or-style');
		expect(rules('<svg><animate attributeName="href" from={u} to="#a" /></svg>')).toContain('no-dynamic-url-or-style');
		expect(rules('<svg><animate attributeName="href" by={u} /></svg>')).toContain('no-dynamic-url-or-style');
		expect(rules('<svg><animate attributeName={a} values="0;1" /></svg>')).toContain('no-dynamic-url-or-style');
		expect(rules('<svg><set attributeName="href" to="javascript:alert(1)" /></svg>')).toContain('no-script-url');
		expect(rules('<svg><animate attributeName="opacity" values="0;1" dur="1s" /></svg>')).toEqual([]);
	});

	it('C: <svelte:element> is banned with any this', () => {
		expect(rules('<svelte:element this="meta" content={u} />')).toContain('no-svelte-element');
		expect(rules('<svelte:element this={tag}>x</svelte:element>')).toContain('no-svelte-element');
		expect(rules('<svelte:element this="p">x</svelte:element>')).toContain('no-svelte-element');
		expect(rules('<p>x</p>')).toEqual([]);
	});

	it('C: <link imagesrcset> is a URL sink', () => {
		expect(rules('<link rel="preload" as="image" imagesrcset={u} />')).toContain('no-dynamic-meta');
		expect(rules('<img alt="" imagesrcset={u} />')).toContain('no-dynamic-url-or-style');
		expect(rules('<link rel="stylesheet" href="/boot.css" />')).toEqual([]);
	});

	it('bans dangerous elements and dynamic <svelte:head> content', () => {
		expect(rules('<iframe src="/x" title="x"></iframe>')).toContain('no-banned-element');
		expect(rules('<object data="/x" title="x"></object>')).toContain('no-banned-element');
		expect(rules('<embed src="/x" />')).toContain('no-banned-element');
		expect(rules('<base href="/" />')).toContain('no-banned-element');
		expect(rules('<div><script>alert(1)</script></div>')).toContain('no-banned-element');
		expect(rules('<div><style>{css}</style></div>')).toContain('no-banned-element');
		expect(rules('<svelte:head><title>{t}</title></svelte:head>')).toContain('no-dynamic-head');
		expect(rules('<svelte:head><title>sift</title></svelte:head>')).toEqual([]);
	});

	it('bans spreads on components too', () => {
		expect(rules('<script>import C from "./C.svelte";</script><C {...props} />')).toContain('no-spread');
		expect(rules('<script>import C from "./C.svelte";</script><C {value} />')).toEqual([]);
	});
});

describe('defect A: comments and strings can no longer hide code', () => {
	it('a /* in a string does not blank what follows', () => {
		expect(ts("const a = '/*'; el.innerHTML = x; const b = '*/';")).toContain('no-raw-html');
		expect(ts("const a = '/*'; const t = 'set innerHTML here'; const b = '*/';")).toEqual([]);
	});

	it('a // in a string does not blank the rest of the line', () => {
		expect(ts("const p = '//'; el.innerHTML = x;")).toContain('no-raw-html');
		expect(ts("const p = 'https://example.com'; el.innerHTML = x;")).toContain('no-raw-html');
		expect(ts('// el.innerHTML = x\n/* el.outerHTML = x */')).toEqual([]);
	});

	it('a /* inside a // comment does not blank the next lines', () => {
		expect(ts('// fixtures/*.json\nel.innerHTML = x;\n// */')).toContain('no-raw-html');
		expect(ts('// fixtures/*.json\nconst ok = 1;\n// */')).toEqual([]);
	});

	it('a </script> inside a .ts string does not end the module early', () => {
		expect(ts("const s = '</script>'; el.innerHTML = x;")).toContain('no-raw-html');
		expect(ts("const s = '<script>alert(1)</script>';\n// </script>\nconst t = `</SCRIPT >`;")).toEqual([]);
		// Outside a string the rewritten tag is still a syntax error.
		expect(ts('const x = 1;\n</script>\nel.innerHTML = x;')).toContain('parse');
	});

	it('regression: a sink inserted into the real mock.ts at the reviewed positions is reported three times', () => {
		const lines = mockSource.split('\n');
		// Found rather than pinned, so an import added above it does not
		// break the test (it was line 40 when the positions were reviewed).
		const glob = lines.findIndex((line) => line.includes("'./fixtures/*.json'"));
		expect(glob).toBeGreaterThan(9);
		const sink = 'document.body.innerHTML = location.hash';
		// Line 10 (a comment), the blank line before the FIXTURES doc comment
		// and a line inside its array literal (1-based: 10, glob-2, glob+3),
		// inserted bottom-up so the indices stay valid. The last sits inside an
		// array literal, so the sink is an expression element there (a statement
		// would be a syntax error, which is also a failure, but not the one this
		// test is about).
		lines.splice(glob + 2, 0, `${sink},`);
		lines.splice(glob - 3, 0, `${sink};`);
		lines.splice(9, 0, `${sink};`);
		const findings = lintScript('src/lib/api/mock.ts', lines.join('\n'));
		expect(findings.map((f) => [f.line, f.rule])).toEqual([
			[10, 'no-raw-html'],
			[glob - 1, 'no-raw-html'],
			[glob + 5, 'no-raw-html']
		]);
		expect(lintScript('src/lib/api/mock.ts', mockSource)).toEqual([]);
	});

	it('a file that does not parse is a failure, never a skip', () => {
		expect(ts('const = ;')).toEqual(['parse']);
		expect(rules('<div><p>unclosed')).toEqual(['parse']);
		expect(rules('<script>let x = ;</script><p>x</p>')).toEqual(['parse']);
		expect(lintSource('x.ts', 'const = ;').root).toBeNull();
		expect(lintSource('x.png', 'a{}').findings.map((f) => f.rule)).toEqual(['parse']);
		// `with` is refused by the module parser.
		expect(ts('with (el) { innerHTML = x; }')).toEqual(['parse']);
	});
});

describe('defect B: script sinks', () => {
	it('logical and compound assignment to a raw-HTML property', () => {
		for (const op of ['||=', '??=', '&&=', '+=', '=']) expect(ts(`el.innerHTML ${op} x;`)).toContain('no-raw-html');
		expect(ts('el.textContent ||= x; el.textContent ??= x;')).toEqual([]);
	});

	it('a property name held in a variable', () => {
		expect(ts("const k = 'inner' + 'HTML'; el[k] = x;")).toEqual(expect.arrayContaining(['no-raw-html', 'no-computed-write']));
		expect(ts('el[k] = x;')).toContain('no-computed-write');
		expect(ts('el[k](x);')).toContain('no-computed-call');
		expect(ts("const v = rows[index]; const w = map['key']; const z = list[0]; obj['title'] = v;")).toEqual([]);
	});

	it('Reflect.set', () => {
		expect(ts("Reflect.set(el, 'innerHTML', x);")).toContain('no-code-exec');
		expect(ts('Reflect.set(el, k, x);')).toContain('no-code-exec');
		expect(ts("map.set('innerText', x);")).toEqual([]);
	});

	it('Object.assign onto an element', () => {
		expect(ts('Object.assign(el, { innerHTML: x });')).toContain('no-raw-html');
		expect(ts('Object.assign(el, { href: u });')).toContain('no-reflection');
		expect(ts('Object.assign(el, data);')).toContain('no-reflection');
		expect(ts('Object.assign(check, { optional: true }); const c = Object.assign({}, a, b);')).toEqual([]);
	});

	it('Object.assign inside {@attach}', () => {
		expect(rules('<div {@attach (n) => Object.assign(n, { innerHTML: x })}></div>')).toContain('no-raw-html');
		expect(rules('<div {@attach (n) => Object.assign(n, d)}></div>')).toContain('no-reflection');
		expect(rules('<div {@attach (n) => n.focus()}></div>')).toEqual([]);
	});

	it('String.raw as a computed key', () => {
		expect(ts('el[String.raw`innerHTML`] = x;')).toContain('no-raw-html');
		expect(ts("el[`inner${'HTML'}`] = x;")).toContain('no-raw-html');
		expect(ts('const s = String.raw`C:\\dir`;')).toEqual([]);
	});

	it('setAttributeNS / setAttribute with a URL or markup attribute', () => {
		expect(ts("el.setAttributeNS(null, 'href', u);")).toContain('no-attribute-sink');
		expect(ts("el.setAttributeNS('http://www.w3.org/1999/xlink', 'xlink:href', u);")).toContain('no-attribute-sink');
		for (const name of ['srcset', 'action', 'formaction', 'data', 'poster', 'srcdoc', 'style', 'ONCLICK', 'content']) {
			expect(ts(`el.setAttribute('${name}', v);`)).toContain('no-attribute-sink');
		}
		expect(ts('el.setAttribute(name, v);')).toContain('no-attribute-sink');
		expect(ts("el.toggleAttribute(name);")).toContain('no-attribute-sink');
		expect(ts("el.setAttribute('id', v);")).toContain('no-attribute-sink');
		expect(ts("const a = document.createAttribute('href');")).toContain('no-attribute-sink');
		expect(ts("el.setAttribute('data-theme', name); el.setAttributeNS(null, 'width', '10'); el.toggleAttribute('hidden');")).toEqual([]);
	});

	it('URL property writes', () => {
		for (const prop of ['src', 'href', 'srcdoc', 'srcset', 'action', 'formAction', 'data', 'poster', 'ping']) {
			expect(ts(`el.${prop} = u;`).length).toBeGreaterThan(0);
		}
		expect(ts('el.style.cssText = s;')).toContain('no-style-sink');
		expect(ts('rule.cssText = s;')).toContain('no-url-sink');
		expect(ts('const h = a.href; const s = img.src; const d = rec.data;')).toEqual([]);
	});

	it('location writes and calls', () => {
		expect(ts('location.href = u;')).toContain('no-navigation');
		expect(ts('location = u;')).toContain('no-navigation');
		expect(ts('window.location = u;')).toContain('no-navigation');
		expect(ts('document.location.href = u;')).toContain('no-navigation');
		expect(ts('location.assign(u);')).toContain('no-navigation');
		expect(ts('location.replace(u);')).toContain('no-navigation');
		expect(ts('const l = location; l.assign(u);')).toContain('no-navigation');
		expect(ts('const p = location.pathname; const h = window.location.hash;')).toEqual([]);
	});

	it('window.open', () => {
		expect(ts('window.open(u);')).toContain('no-navigation');
		expect(ts('open(u);')).toContain('no-navigation');
		expect(ts('const o = window.open;')).toContain('no-navigation');
		expect(ts('x.open(u);')).toContain('no-navigation');
		// A locally declared `open` is not window.open; a dialog's .open flag is data.
		expect(ts('function open(row: string) { return row; }\nopen(r);\ndialog.open = true;')).toEqual([]);
		expect(rules('<script>let { open } = $props();</script>{#if open}<p>x</p>{/if}')).toEqual([]);
		expect(rules('<script>function f() { let open = 1; return open; }</script><button onclick={() => open(u)}>x</button>')).toContain(
			'no-navigation'
		);
	});

	it('Function with or without new, and eval', () => {
		expect(ts('Function(x)();')).toContain('no-code-exec');
		expect(ts('new Function(x)();')).toContain('no-code-exec');
		expect(ts('eval(x);')).toContain('no-code-exec');
		expect(ts('const fn = (y: number) => y + 1;')).toEqual([]);
	});

	it('setTimeout / setInterval only with a function expression', () => {
		expect(ts("setTimeout('alert(1)', 1);")).toContain('no-code-exec');
		expect(ts('setTimeout(code, 1);')).toContain('no-code-exec');
		expect(ts('window.setInterval(code, 1);')).toContain('no-code-exec');
		expect(ts('const st = setTimeout;')).toContain('no-code-exec');
		expect(ts('setTimeout(() => tick(), 1); setInterval(function () { tick(); }, 5);')).toEqual([]);
		expect(ts('let t: ReturnType<typeof setTimeout> | null = null;')).toEqual([]);
	});

	it('import() and workers with a non-constant argument', () => {
		expect(ts('import(url);')).toContain('no-code-exec');
		expect(ts('new Worker(url);')).toContain('no-code-exec');
		expect(ts('new SharedWorker(url);')).toContain('no-code-exec');
		expect(ts("import('./static-module.ts'); new Worker('/worker.js');")).toEqual([]);
	});

	it('raw-HTML methods and constructors', () => {
		expect(ts('el.setHTMLUnsafe(u);')).toContain('no-raw-html');
		expect(ts('Document.parseHTMLUnsafe(u);')).toContain('no-raw-html');
		expect(ts('document.write(u); document.writeln(u);')).toContain('no-raw-html');
		expect(ts("el.insertAdjacentHTML('beforeend', u);")).toContain('no-raw-html');
		expect(ts('new DOMParser().parseFromString(u, "text/html");')).toContain('no-raw-html');
		expect(ts("document.execCommand('insertHTML', false, u);")).toContain('no-raw-html');
		expect(ts("const copied = document.execCommand('copy'); el.insertAdjacentText('beforeend', u);")).toEqual([]);
		// Reading markup is still naming the sink: the allow-list says don't.
		expect(ts('const same = a.innerHTML === b;')).toContain('no-raw-html');
	});

	it('a sink split across lines is reported on its line', () => {
		expect(lintScript('x.ts', 'el.innerHTML\n  = u;').map((f) => f.line)).toEqual([1]);
		expect(lintScript('x.ts', 'el\n  .outerHTML =\n  u;').map((f) => f.line)).toEqual([1]);
		expect(lintScript('x.ts', 'el.insertAdjacentHTML\n(\n"beforeend", u);')).not.toEqual([]);
	});

	it('scripts inside components are checked, both instance and module', () => {
		expect(rules('<script module lang="ts">export const f = (el: Element) => (el.innerHTML = "x");</script>')).toContain('no-raw-html');
		expect(rules('<script lang="ts">let el: HTMLElement; $effect(() => { el.outerHTML = x; });</script><div bind:this={el}></div>')).toContain('no-raw-html');
	});
});

describe('style and the one sanctioned style write', () => {
	it('allows exactly cssHeight in src/lib/dom.ts', () => {
		expect(lintScript('src/lib/dom.ts', domSource)).toEqual([]);
		expect(lintScript('src\\lib\\dom.ts', domSource)).toEqual([]);
		expect(lintScript('/src/lib/dom.ts', domSource)).toEqual([]);
	});

	it('the same code anywhere else, or another property, is a finding', () => {
		expect(lintScript('src/lib/other.ts', domSource).map((f) => f.rule)).toContain('no-style-sink');
		const background = domSource.replace("setProperty('height'", "setProperty('background'");
		expect(lintScript('src/lib/dom.ts', background).map((f) => f.rule)).toContain('no-style-sink');
		const renamed = domSource.replace('function cssHeight', 'function cssAnything');
		expect(lintScript('src/lib/dom.ts', renamed).map((f) => f.rule)).toContain('no-style-sink');
	});

	it('other style writes', () => {
		expect(ts('el.style.background = u;')).toContain('no-style-sink');
		expect(ts('el.style = s;')).toContain('no-url-sink');
		expect(ts("el.style.setProperty('height', '1px');")).toContain('no-style-sink');
		expect(ts('sheet.insertRule(css);')).toContain('no-style-sink');
		expect(ts('new CSSStyleSheet();')).toContain('no-style-sink');
		expect(ts('const h = el.style.height;')).toEqual([]);
	});
});

// Attempts to get past the lint. Each is either caught, or pinned as a known
// limit (listed in the lint-rules.ts header and the README).
describe('bypass attempts', () => {
	const caught: [string, string][] = [
		['destructuring a sink', 'const { innerHTML } = el;'],
		['destructuring-assignment target', '({ a: el[k] } = src);'],
		['array-pattern target', '[el[k]] = [x];'],
		['for-of target', 'for (el[k] of xs) {}'],
		['update / delete', 'el[k]++; delete el[j];'],
		['getter key', 'const o = { get innerHTML() { return 1; } };'],
		['class setter key', 'class X { set outerHTML(v: string) {} }'],
		['tagged template eval', 'eval`x`;'],
		['computed tag', 'el[k]`x`;'],
		['optional-chaining call', "el?.insertAdjacentHTML?.('beforeend', x);"],
		['assembled global name', "globalThis['ev' + 'al'](x);"],
		['indirect eval', '(0, eval)(x);'],
		['eval alias', 'const e = eval;'],
		['descriptor setter', "Object.getOwnPropertyDescriptor(Element.prototype, 'innerHTML').set.call(el, x);"],
		['prototype walk', 'Object.getPrototypeOf(el).constructor;'],
		['__proto__', 'const p = el.__proto__;'],
		['__proto__ key', 'const o = { __proto__: el };'],
		['Function via constructor', "(async () => {}).constructor('code')();"],
		['createElement script', "document.createElement('script');"],
		['createElement variable', 'document.createElement(tag);'],
		['createElementNS script', "document.createElementNS(ns, 'svg:script');"],
		['Range fragment', 'new Range().createContextualFragment(x);'],
		['window alias', 'const w = window; w.open(u);'],
		['document alias', 'const d = document; d.write(x);'],
		['computed global read', 'const f = window[k];'],
		['shell plugin', "import { open as o } from '@tauri-apps/plugin-shell';"],
		['opener command string', "invoke('plugin:opener|open_url', { url });"],
		['worker from import.meta', "new Worker(new URL('./w.ts', import.meta.url));"],
		['call/apply/bind', 'fn.call(el, x); fn.apply(el, [x]); fn.bind(el);'],
		['defineProperty', "Object.defineProperty(el, 'title', { set: f });"],
		['TS cast around a sink', '(el as any).innerHTML = x; el!.outerHTML = x;'],
		['satisfies around a key', "el[('inner' + 'HTML') satisfies string] = x;"],
		['attribute node', "el.getAttributeNode('href')!.value = u;"],
		['setAttribute alias', 'const sa = el.setAttribute; sa.call(el, n, v);'],
		['serviceWorker', "navigator.serviceWorker.register('/sw.js');"]
	];
	for (const [label, source] of caught) {
		it(`caught: ${label}`, () => {
			const found = ts(source);
			expect(found).not.toEqual([]);
			expect(found).not.toContain('parse');
		});
	}

	it('caught: sinks in template expressions (attach, snippet, handler, use:, @const, if)', () => {
		expect(rules('<div {@attach (n) => { n.innerHTML = x; }}></div>')).toContain('no-raw-html');
		expect(rules('{#snippet s(a = eval(x))}<p>{a}</p>{/snippet}')).toContain('no-code-exec');
		expect(rules('<button onclick={() => (el.outerHTML = x)}>x</button>')).toContain('no-raw-html');
		expect(rules("<div use:act={(n) => n.insertAdjacentHTML('afterbegin', x)}></div>")).toContain('no-raw-html');
		expect(rules('{#each xs as x}{@const y = Function(x)}<p>{y}</p>{/each}')).toContain('no-code-exec');
		expect(rules('{#if eval(c)}<p>x</p>{/if}')).toContain('no-code-exec');
		expect(rules('<p>{el.innerHTML}</p>')).toContain('no-raw-html');
	});

	it('known limit: a DOM method re-homed under an innocent name is not seen', () => {
		// A dynamic READ is legal and `el.x =` writes a constant, harmless key.
		// Left to the CSP and code review (documented in the lint header).
		expect(ts('const f = el[k]; el.x = f; el.x(where, x);')).toEqual([]);
	});

	it('allows an anchor href that is resolve() of a string literal, nothing else', () => {
		expect(rules(`<a href={resolve('/scan')}>x</a>`)).toEqual([]);
		expect(rules(`<a href="{resolve('/settings')}?group=ai">x</a>`)).toEqual([]);
		expect(rules('<a href={resolve(u)}>x</a>')).toContain('no-dynamic-url-or-style');
		expect(rules(`<a href={resolve('/a', u)}>x</a>`)).toContain('no-dynamic-url-or-style');
		expect(rules(`<a href={resolve('https://evil.example')}>x</a>`)).toContain('no-dynamic-url-or-style');
		expect(rules(`<a href="{u}{resolve('/scan')}">x</a>`)).toContain('no-dynamic-url-or-style');
		expect(rules(`<img src={resolve('/scan')} />`)).toContain('no-dynamic-url-or-style');
	});

	it('known limit: SvelteKit goto() arguments are not checked', () => {
		expect(ts('goto(userUrl);')).toEqual([]);
	});
});

// Fixes from the independent review of the rewrite.
describe('review fixes', () => {
	/** Rule ids for any file type. */
	const file = (path: string, source: string) => lintSource(path, source).findings.map((f) => f.rule);

	it('1: <svelte:options> is walked (customElement code ships)', () => {
		const evil =
			'<svelte:options customElement={{ tag: "x-a", extend: (C) => class extends C { connectedCallback() { this.innerHTML = window.name; } } }} />';
		expect(rules(evil)).toContain('no-raw-html');
		expect(rules('<svelte:options customElement={{ tag: "x-a" }} />')).toEqual([]);
	});

	it('1: every object reachable from parse() is visited, for every Svelte construct', () => {
		const everything = `
<svelte:options customElement={{ tag: 'x-all', props: { a: { type: 'String' } }, extend: (C) => C }} />
<script module lang="ts">
	export const m: number = 1;
	export type T = { a: string };
</script>
<script lang="ts" generics="G">
	import C from './C.svelte';
	let { a, children }: { a: string; children: () => unknown } = $props();
	let el: HTMLElement | undefined = $state();
	let list = $state([1, 2]);
	const d = $derived(list.length);
	function act(node: HTMLElement, p: number) { return { update() {}, destroy() {} }; }
	function fade(node: HTMLElement) { return { duration: 1 }; }
	function flip(node: HTMLElement, s: unknown) { return { duration: 1 }; }
	$effect(() => { void a; });
</script>
<svelte:window onresize={() => {}} bind:innerWidth={list[0]} />
<svelte:body onclick={() => {}} />
<svelte:document onvisibilitychange={() => {}} />
<svelte:head><title>static</title></svelte:head>
<svelte:boundary onerror={(e) => void e}>
	{#snippet failed(err, reset)}<button onclick={reset}>{String(err)}</button>{/snippet}
	<p>ok</p>
</svelte:boundary>
{#if a}<p>{a}</p>{:else if d}<p>{d}</p>{:else}<p>no</p>{/if}
{#each list as item, i (item)}
	{@const doubled = item * 2}
	<li animate:flip={{ delay: i }} class:on={i > 0}>{doubled}</li>
{:else}<p>empty</p>{/each}
{#await Promise.resolve(1)}<p>…</p>{:then value}<p>{value}</p>{:catch error}<p>{String(error)}</p>{/await}
{#key d}<p>{d}</p>{/key}
{#snippet row(x: number, { y } = { y: 1 })}<p>{x}{y}</p>{/snippet}
{@render row(1)}
{@render children?.()}
{@debug a, d}
<div bind:this={el} use:act={1} transition:fade in:fade out:fade={{}} onclick={() => {}} on:keydown={() => {}} {@attach (n) => void n} title="a {a} b" data-x={d} hidden>
	<C {a} prop={d} bind:value={list[1]} let:slotted><span slot="s">{slotted}</span></C>
	<slot name="s" />
	<svelte:fragment slot="f">frag</svelte:fragment>
	<textarea bind:value={a}></textarea>
	<input bind:group={list} type="checkbox" value={1} />
	<!-- a comment -->
</div>
<style>
	p { color: red; }
</style>`;
		expect(unwalkedPaths(everything)).toEqual([]);
	});

	it('2: Object.assign onto .style (or any use of .style other than el.style.prop)', () => {
		expect(ts('Object.assign(el.style, { backgroundImage: `url(${u})` });')).toContain('no-style-sink');
		expect(ts('Object.assign(el.attributeStyleMap, {});')).toContain('no-style-sink');
		expect(ts('const s = el.style; s.backgroundImage = u;')).toContain('no-style-sink');
		expect(ts('const { style } = el;')).toContain('no-global-alias');
		expect(ts('const { classList: c } = el; const { defaultView } = el.ownerDocument;')).toContain('no-global-alias');
		expect(ts('const { title, style: _ignored = 1 } = props;')).toContain('no-global-alias');
		expect(ts('const { title, height } = props;')).toEqual([]);
		expect(ts('el.style.cssText = s;')).toContain('no-style-sink');
		expect(ts("el.style.setProperty('height', '1px');")).toContain('no-style-sink');
		expect(ts('const h = el.style.height; const w = el.style.width;')).toEqual([]);
	});

	it('3: stylesheets: no @import, no remote or escaped url(), same-origin and data: allowed', () => {
		expect(file('a.css', '@import "x.css";')).toContain('no-remote-css');
		expect(file('a.css', 'a { background: url(https://evil.example/x.png); }')).toContain('no-remote-css');
		expect(file('a.css', 'a { background: url(//evil.example/x.png); }')).toContain('no-remote-css');
		expect(file('a.css', 'a { background: \\75rl(https://evil.example/x.png); }')).toContain('no-remote-css');
		expect(file('a.css', "a { background-image: image-set('https://evil.example/x.png' 1x); }")).toContain('no-remote-css');
		expect(file('a.css', '@font-face { font-family: x; src: url("https://evil.example/f.woff"); }')).toContain('no-remote-css');
		expect(file('a.css', 'a { color: red; background: url(/img/x.png), url("data:image/png;base64,AA=="); }')).toEqual([]);
		expect(rules('<p>x</p><style>p { background: url(https://evil.example/x.png); }</style>')).toContain('no-remote-css');
		expect(rules('<p>x</p><style>p { background: url(./x.png); }</style>')).toEqual([]);
	});

	it('3: the HTML shell: only an empty same-origin <script src>, no handlers, no remote URLs', () => {
		expect(file('src/app.html', appHtml)).toEqual([]);
		const shell = (head: string) => `<!doctype html><html><head>${head}%sveltekit.head%</head><body>%sveltekit.body%</body></html>`;
		expect(file('src/app.html', shell('<script>alert(1)</script>'))).toContain('no-inline-script');
		expect(file('src/app.html', shell('<script src="https://evil.example/x.js"></script>'))).toContain('no-inline-script');
		expect(file('src/app.html', shell('<script src="%sveltekit.assets%/x.js">alert(1)</script>'))).toContain('no-inline-script');
		expect(file('src/app.html', shell('<link rel="stylesheet" href="https://evil.example/x.css" />'))).toContain('no-remote-link');
		expect(file('src/app.html', shell('<meta http-equiv="refresh" content="0;url=https://evil.example" />'))).toContain('no-meta-refresh');
		expect(file('src/app.html', shell('<img src="x" onerror="alert(1)" />'))).toContain('no-inline-handler');
		expect(file('src/app.html', shell('<style>p{}</style>'))).toContain('no-banned-element');
		expect(file('src/app.html', shell('<script src="%sveltekit.assets%/x.js"></script><link rel="icon" href="%sveltekit.assets%/i.png" />'))).toEqual([]);
		// Any other HTML file is an unknown type.
		expect(file('src/other.html', appHtml)).toEqual(['parse']);
	});

	it('3: SVG assets with active content fail; a plain one passes', () => {
		expect(file('static/a.svg', '<svg><script>alert(1)</script></svg>')).toContain('no-active-svg');
		expect(file('static/a.svg', '<svg onload="alert(1)"></svg>')).toContain('no-active-svg');
		expect(file('static/a.svg', '<svg><foreignObject><p>x</p></foreignObject></svg>')).toContain('no-active-svg');
		expect(file('static/a.svg', '<svg><a href="javascript:alert(1)"><rect /></a></svg>')).toContain('no-active-svg');
		expect(file('static/a.svg', '<svg viewBox="0 0 1 1"><rect width="1" height="1" fill="#000" /></svg>')).toEqual([]);
	});

	it('3: data files must parse; unknown file types fail', () => {
		expect(file('x.json', '{"a": 1}')).toEqual([]);
		expect(file('x.jsonl', '{"a": 1}\n{"b": 2}\n')).toEqual([]);
		expect(file('x.json', '{oops')).toEqual(['parse']);
		expect(file('x.jsonl', '{"a": 1}\n{oops\n')).toEqual(['parse']);
		expect(file('static/x.png', '\u0089PNG')).toEqual(['parse']);
		expect(file('src/x.wasm', '')).toEqual(['parse']);
	});

	it('4: window-like members and destructuring from them', () => {
		expect(ts('globalThis.window.open(u);')).toContain('no-navigation');
		expect(ts('const w = document.defaultView!; w.location.href = u;')).toContain('no-global-alias');
		expect(ts('const { open } = globalThis.window;')).toContain('no-global-alias');
		expect(ts('const { location: l } = window;')).toContain('no-global-alias');
		expect(ts('const { eval: e } = document.defaultView;')).toContain('no-global-alias');
		expect(ts('const f = document.defaultView[k];')).toContain('no-global-alias');
		expect(ts('const t = rect.top; const p = node.parent; const w = globalThis.window.innerWidth;')).toEqual([]);
		// A locally declared `open` destructured from props is still fine.
		expect(rules('<script>let { open } = $props();</script>{#if open}<p>x</p>{/if}')).toEqual([]);
	});

	it('4: navigation.navigate, attribute nodes, href.baseVal', () => {
		expect(ts('navigation.navigate(u);')).toContain('no-navigation');
		expect(ts('window.navigation.navigate(u);')).toContain('no-navigation');
		expect(ts("el.attributes.getNamedItem('href')!.value = u;")).toContain('no-attribute-sink');
		expect(ts('el.attributes[i].value = u;')).toContain('no-attribute-sink');
		expect(ts('a.href.baseVal = u;')).toContain('no-url-sink');
		expect(ts("const n = el.getAttribute('href'); const b = a.href.baseVal; goto('/x');")).toEqual([]);
	});

	it('4: .animate() keyframes', () => {
		expect(ts('el.animate(kf, 100);')).toContain('no-style-sink');
		expect(ts('el.animate({ backgroundImage: [u] }, 100);')).toContain('no-style-sink');
		expect(ts("el.animate([{ 'background-image': u }], 100);")).toContain('no-style-sink');
		expect(ts('el.animate([{ ...kf }], 100);')).toContain('no-style-sink');
		expect(ts('el.animate([{ opacity: 0 }, { opacity: o, transform: t }], 200);')).toEqual([]);
	});

	it('4: className / classList only with constants or cls()', () => {
		expect(ts('el.className = x;')).toContain('no-dynamic-class');
		expect(ts('el.className += x;')).toContain('no-dynamic-class');
		expect(ts('el.classList.add(x);')).toContain('no-dynamic-class');
		expect(ts('el.classList.toggle(x, on);')).toContain('no-dynamic-class');
		expect(ts('el.classList.replace("a", x);')).toContain('no-dynamic-class');
		expect(ts('el.classList.value = x;')).toContain('no-dynamic-class');
		expect(ts('const cl = el.classList;')).toContain('no-dynamic-class');
		expect(
			ts("el.className = 'a'; el.className = cls(c); el.classList.add('a', cls(c)); el.classList.toggle('on', x); const has = el.classList.contains(x);")
		).toEqual([]);
		// A data object's `className` key is not a DOM write.
		expect(ts("const col = { key: 'site', className: 'c-site' };")).toEqual([]);
	});

	it('6: cheap extras: Audio, FontFace, WebAssembly, createRawSnippet, import = require, meta refresh, remote <link>', () => {
		expect(ts('new Audio(u);')).toContain('no-url-sink');
		expect(ts("new Audio('/ping.ogg'); new Audio();")).toEqual([]);
		expect(ts('new FontFace("x", src);')).toContain('no-style-sink');
		expect(ts('WebAssembly.instantiate(bytes);')).toContain('no-code-exec');
		expect(ts('const s = createRawSnippet(() => ({ render: () => html }));')).toContain('no-raw-html');
		expect(ts("import shell = require('@tauri-apps/plugin-shell');")).toContain('no-navigation');
		expect(rules('<svelte:head><meta http-equiv="refresh" content="0;url=/x" /></svelte:head>')).toContain('no-meta-refresh');
		expect(rules('<svelte:head><link rel="preload" href="https://evil.example/x" /></svelte:head>')).toContain('no-remote-link');
		expect(rules('<svelte:head><link rel="icon" href="/favicon.png" /><meta name="robots" content="none" /></svelte:head>')).toEqual([]);
	});
});

describe('exemptions', () => {
	it('exempts exactly the lint itself, and tests no shipped file imports', () => {
		expect(isExempt('src/lib/safety/lint-rules.ts')).toBe(true);
		expect(isExempt('src/lib/safety/lint-rules.test.ts')).toBe(true);
		expect(isExempt('src\\lib\\safety\\lint-rules.ts')).toBe(true);
		expect(isExempt('src/lib/run/reducer.test.ts')).toBe(true);
		expect(isExempt('src/lib/api/client.ts')).toBe(false);
		expect(isExempt('src/lib/dom.ts')).toBe(false);
		// Another file in lib/safety, or a lib/safety directory elsewhere, is linted.
		expect(isExempt('src/lib/safety/other.ts')).toBe(false);
		expect(isExempt('src/routes/lib/safety/x.ts')).toBe(false);
	});

	it('a test file imported by a non-test file is linted', () => {
		const reports = [
			lintSource('src/routes/+page.svelte', "<script>import { h } from './helpers.test.ts';</script><p>{h}</p>"),
			lintSource('src/routes/other.test.ts', "import { x } from './unused.test';")
		];
		const imported = importedBaseNames(reports);
		expect(isExempt('src/routes/helpers.test.ts', imported)).toBe(false);
		// Imported only by another test: still exempt.
		expect(isExempt('src/routes/unused.test.ts', imported)).toBe(true);
		expect(isExempt('src/lib/run/reducer.test.ts', imported)).toBe(true);
	});
});

describe('the app itself passes the safety lint', () => {
	// Every file under src/ and static/, whatever its type -- as the CLI does.
	const sources: Record<string, unknown> = {
		...import.meta.glob('/src/**/*', { query: '?raw', import: 'default', eager: true }),
		...import.meta.glob('../../../static/**/*', { query: '?raw', import: 'default', eager: true })
	};
	const all = Object.entries(sources).map(([path, source]) => lintSource(path, source as string));
	const imported = importedBaseNames(all);
	const reports = all.filter((r) => !isExempt(r.file, imported));

	it('finds the files', () => {
		expect(reports.filter((r) => r.file.endsWith('.svelte')).length).toBeGreaterThan(10);
		expect(reports.some((r) => r.file.endsWith('theme-boot.js'))).toBe(true);
		expect(reports.some((r) => r.file.endsWith('.svelte.ts'))).toBe(true);
		expect(reports.some((r) => r.file.endsWith('app.html') && r.kind === 'html')).toBe(true);
		expect(reports.filter((r) => r.kind === 'inert').length).toBeGreaterThan(10);
		// Exempt are exactly the lint's own files and the unimported tests.
		const exempt = all.filter((r) => isExempt(r.file, imported)).map((r) => r.file);
		expect(exempt.every((f) => f.includes('/lib/safety/lint-rules') || f.endsWith('.test.ts'))).toBe(true);
	});

	it('parsed every file: the walker entered each AST root', () => {
		const expectedRoot = (f: string) =>
			f.endsWith('.svelte') || f.endsWith('.html')
				? 'Root'
				: f.endsWith('.css')
					? 'StyleSheetFile'
					: /\.jsonl?$/.test(f)
						? 'JSON'
						: f.endsWith('.woff2')
							? 'WOFF2'
							: f.endsWith('/OFL.txt')
								? 'LicenseText'
								: 'Program';
		const walked = reports.filter((r) => r.root === expectedRoot(r.file) && r.nodes > 0);
		expect(walked.map((r) => r.file)).toEqual(reports.map((r) => r.file));
	});

	it('has no findings', () => {
		expect(reports.flatMap((r) => r.findings)).toEqual([]);
	});
});

// Fonts (TAURI_UI_DESIGN.md 5.1): .woff2 and the OFL text, under static/fonts/ only.
describe('bundled fonts', () => {
	const rules = (path: string, source: string) => lintSource(path, source).findings.map((f) => f.rule);
	const woff2 = 'wOF2' + String.fromCharCode(0, 1) + 'binary';

	it('accepts a WOFF2 file and the OFL text directly under static/fonts/', () => {
		const font = lintSource('static/fonts/IBMPlexSans-Regular-Latin1.woff2', woff2);
		expect(font.findings).toEqual([]);
		expect(font.root).toBe('WOFF2');
		expect(font.kind).toBe('inert');
		expect(lintSource(String.raw`static\fonts\IBMPlexMono-Medium-Latin1.woff2`, woff2).findings).toEqual([]);
		const ofl = lintSource('static/fonts/OFL.txt', 'This Font Software is licensed under the SIL Open Font License, Version 1.1.');
		expect(ofl.findings).toEqual([]);
		expect(ofl.root).toBe('LicenseText');
	});

	it('rejects the same files anywhere else', () => {
		expect(rules('static/x.woff2', woff2)).toEqual(['parse']);
		expect(rules('src/lib/fonts/a.woff2', woff2)).toEqual(['parse']);
		expect(rules('static/fonts/sub/a.woff2', woff2)).toEqual(['parse']);
		expect(rules('static/OFL.txt', 'SIL Open Font License')).toEqual(['parse']);
		expect(rules('static/fonts/notes.txt', 'SIL Open Font License')).toEqual(['parse']);
		expect(rules('static/fonts/a.woff', 'wOFF')).toEqual(['parse']);
		expect(rules('static/fonts/a.ttf', String.fromCharCode(0, 1, 0, 0))).toEqual(['parse']);
	});

	it('rejects a file that is not what its name says', () => {
		expect(rules('src/static/fonts/a.woff2', woff2)).toEqual(['parse']);
		expect(rules('static/fonts/evil.woff2', '<script>alert(1)</script>')).toEqual(['parse']);
		expect(rules('static/fonts/OFL.txt', 'anything else')).toEqual(['parse']);
	});
});
