// Safety lint: user-derived text (usernames, scraped profile values, model
// output, URLs from the sites being scanned) is never markup, never a URL the
// webview loads, never an inline style, and never code.
//
// This is the THIRD line of defence. The first is Svelte's escaping `{value}`
// interpolation, the second the CSP (`script-src 'self'`, `style-src 'self'`).
// The lint's job is to stop anyone opening a raw-HTML, URL, style or code sink
// by accident. It runs on every `npm run build`.
//
// It parses; it does not pattern-match text. `.svelte` files go through
// `svelte/compiler`'s `parse` (modern AST): the template is walked as Svelte
// nodes, and the `<script>` / `<script module>` programs and EVERY template
// expression (attribute values, `{@attach}`, `{@const}`, event handlers,
// block conditions, snippet parameters) as ESTree. `.ts` / `.svelte.ts` /
// `.js` / `.mjs` files go through the same parser, as the body of a
// `<script module>` -- so a .ts file and a component's script are read by
// exactly the parser the compiler uses, and one rule set covers both.
// Comments and strings cannot hide code by construction. The walker descends
// into every reachable object, typed node or not (`<svelte:options>` settings
// included); a test checks full reachability. A file that does not parse is a
// FAILURE, never a skip, and every report says which AST root the walker
// visited so the caller can prove each file was really read.
//
// Every other file under src/ and static/ is checked too, and an unknown file
// type FAILS: `src/app.html` (the page shell; only an empty
// `<script src="%sveltekit.assets%/...">`, no on* / style, no http-equiv, no
// remote URL), `.css` and component `<style>` (no @import; url() only to a
// same-origin path or data:, CSS escapes decoded first), `.svg` (fail-closed:
// no script, foreignObject, on*, javascript:, entities, remote href), `.json`
// / `.jsonl` (must parse), and the bundled fonts: `.woff2` and `OFL.txt` directly
// under `static/fonts/` ONLY (a .woff2 must start with the WOFF2 signature, the
// .txt must be the SIL Open Font License); anywhere else they fail. Exempt: this file, its test, and `*.test.ts` files
// that no non-test file imports.
//
// Rules (rule id in brackets):
//
//  Template
//   - `{@html}` [no-html-tag]; `bind:innerHTML` / `bind:outerHTML` [no-markup-binding].
//   - A dynamic value in a URL/markup/style attribute: href, xlink:href, src,
//     srcset, imagesrcset, action, formaction, data, poster, ping, background,
//     cite, codebase, manifest, content, http-equiv, srcdoc, style, longdesc,
//     lowsrc, dynsrc, usemap, archive, classid, icon, xml:base, and the SVG
//     animation attributes to/from/by/values/attributeName
//     [no-dynamic-url-or-style]. The one exception: `<a href={resolve('/lit')}>`
//     (a `resolve` call whose only argument is a string literal starting with
//     `/`), which is how a static in-app link is spelled under the hash router.
//     A static one that is a javascript:/vbscript:/
//     data:text/html URL [no-script-url].
//   - Any dynamic attribute on <meta> / <link> [no-dynamic-meta]; any `on*`
//     attribute given as a string [no-inline-handler]; any `style:` directive
//     [no-dynamic-style]; any `{...spread}` on any element or component
//     [no-spread]; `<svelte:element>` at all [no-svelte-element]; <script>,
//     <style> (nested), <iframe>, <frame>, <frameset>, <object>, <embed>,
//     <base>, <portal>, <applet> elements [no-banned-element]; any dynamic
//     value inside <svelte:head> [no-dynamic-head]; a static
//     `<meta http-equiv="refresh">` [no-meta-refresh]; a `<link>` href /
//     imagesrcset that is not a same-origin path [no-remote-link].
//   - Dynamic `class` only via `cls(...)` [no-dynamic-class]; dynamic `id` /
//     id-reference only via `domId(...)` [no-dynamic-id].
//
//  Script (every program and template expression)
//   - Raw HTML [no-raw-html]: any member access, static or computed with a
//     constant key, any object/pattern/class key, and any constant string,
//     naming innerHTML, outerHTML, srcdoc, insertAdjacentHTML, setHTMLUnsafe,
//     parseHTMLUnsafe, createContextualFragment, DOMParser (member access to
//     write/writeln too); `DOMParser` / `XSLTProcessor` at all;
//     `execCommand` with anything but a literal copy/cut/selectAll.
//   - Computed keys [no-computed-write / no-computed-call]: `obj[expr]` whose
//     key is not a constant is forbidden as the target of any assignment
//     (`=`, compound, `||=` `&&=` `??=`), update, `delete`, destructuring or
//     for-in/of target, and as a call/tag target. Reads stay legal. Computed
//     keys in a fresh object literal (`{[k]: v}`) are legal: a new plain
//     object is not a DOM node. A non-constant key on a window-like object
//     is forbidden even for a read [no-global-alias].
//   - Code execution [no-code-exec]: `eval`, `Function`, `Reflect`, `Proxy`,
//     `importScripts`, `execScript` named at all (identifier or member);
//     `setTimeout` / `setInterval` other than called with a function
//     expression first; `import()` of a non-constant; `Worker` /
//     `SharedWorker` other than `new` with a constant URL; `serviceWorker`;
//     `WebAssembly`. `createRawSnippet` [no-raw-html].
//     `with` [no-with] (the parser already refuses it in a module).
//   - Reflection [no-reflection]: member access named constructor, prototype,
//     __proto__ (also as a literal key), call, apply, bind, defineProperty,
//     defineProperties, getOwnPropertyDescriptor(s), setPrototypeOf,
//     __define/lookup Getter/Setter__; `Object.assign` unless the target is
//     an object literal or every source is an object literal with written-out,
//     harmless keys; `Object.assign` not called.
//   - Navigation / URL [no-url-sink / no-navigation]: writes to .href, .src,
//     .srcset, .imageSrcset, .action, .formAction, .data, .poster, .ping,
//     .cssText, .srcdoc, .background, .cite, .codeBase, .manifest, .content,
//     .httpEquiv, .longDesc, .lowsrc, .useMap, .archive, .classid, .style,
//     .location; `location` (identifier or member) other than reading
//     pathname/search/hash/origin/host/hostname/port/protocol/href; `open`
//     as an identifier, any `.open(...)` call, `.open` on a global object;
//     importing @tauri-apps/plugin-shell or plugin-opener, or naming a
//     `plugin:shell|` / `plugin:opener|` command (also via
//     `import x = require(...)`); any `.navigate()` (Navigation API); writes
//     to `.baseVal` / `.animVal` (`a.href.baseVal = u`); `new Audio(url)` with
//     a non-constant URL. The one way to open a link is the `open_external`
//     command, which Rust validates.
//   - Attributes [no-attribute-sink]: setAttribute / setAttributeNS /
//     toggleAttribute with a non-constant name, or a constant name from the
//     template's URL/markup/style list or `on*`; class / id-reference names
//     with a non-constant value; these three methods other than called;
//     setAttributeNode(NS), setNamedItem(NS), createAttribute(NS),
//     getAttributeNode(NS), `.attributes`, getNamedItem(NS) at all (no route
//     to an Attr node's `.value`).
//   - Elements [no-element-sink]: createElement / createElementNS with a
//     non-constant name or one of script, style, iframe, frame, frameset,
//     object, embed, base, meta, link, portal, applet; either not called.
//   - Style [no-style-sink]: writes to `.style.<x>`; `.style` used other than
//     as `el.style.<prop>` (so not aliased, destructured, assigned or passed,
//     e.g. to `Object.assign`); insertRule, replaceSync, adoptedStyleSheets,
//     styleSheets, sheet, attributeStyleMap, setKeyframes, CSSStyleSheet,
//     FontFace, KeyframeEffect; `.animate()` unless the keyframes are written
//     out with constant keys and no URL-capable property; setProperty --
//     except the one sanctioned style write, `node.style.setProperty('height',
//     ...)` inside `cssHeight` in src/lib/dom.ts, exempted by exact file,
//     function and call shape below.
//   - Identifiers window / globalThis / self / document, and members named
//     window / self / globalThis / defaultView / opener / contentWindow /
//     frames, only as the object of a member access or a `typeof` operand, so
//     they cannot be aliased or destructured [no-global-alias]; nor can
//     `style`, `classList`, `attributeStyleMap`, `location` be destructured.
//   - Classes from script [no-dynamic-class]: `.className =`, `classList.value
//     =` and `classList.add/remove/toggle/replace` only with constants or
//     `cls(...)`, like the template; `.classList` only as `el.classList.x`.
//
// Known limits -- what a syntactic lint cannot see, left to the CSP and code
// review. Do not mistake a green lint for a proof:
//   - Aliasing a DOM method under a new, innocent name and calling it with its
//     receiver: `el.x = el[k]; el.x(...)` (a dynamic READ is legal, and the
//     write `el.x =` is to a constant, harmless-looking key).
//   - Sinks reached through values whose meaning depends on runtime data or
//     types: a string variable passed where TypeScript accepts
//     `string | Function`, a sink method reached through a library, a
//     component that forwards a prop into a sink the lint cannot see
//     (third-party code under node_modules is not linted).
//   - Navigation inside the app through SvelteKit `goto(...)` (Kit refuses
//     external URLs at run time; the lint does not check its argument), and
//     form submission / `requestSubmit` of a static form.
//   - Network requests (`fetch(url)`, `navigator.sendBeacon`): not a sink for
//     markup or navigation; the CSP's `connect-src` governs them.
//   - Anything outside src/ and static/: vite.config.ts, the Rust side, and
//     the CSP itself (tauri.conf.json). `src/app.html` IS checked, but only by
//     the shell rules above, not as a component.
//   - `{@render x()}` of a snippet received as a prop: a snippet is compiled
//     Svelte, so it is only as safe as the component that wrote it (the one
//     raw route, createRawSnippet, is banned).
//   - Getters/setters defined in app classes that wrap a sink are caught only
//     where the sink itself is named; a sink reached purely through prototype
//     data (e.g. structured data from the engine) cannot be traced.
//
// Kept free of Node APIs so the vitest self-test can import it;
// scripts/lint-safety.mjs is the command-line wrapper behind `npm run lint`.

import { parse, parseCss } from 'svelte/compiler';

export type Finding = { file: string; line: number; rule: string; message: string };

/** One file's result. `root` is the type of the AST root the walker entered
 * (`Root` for a component, `Program` for a script) and `nodes` how many nodes
 * it visited; `root === null` means the file was NOT walked. */
export type LintReport = {
	file: string;
	findings: Finding[];
	root: string | null;
	nodes: number;
	/** `code`: a component or module, walked as an AST; `html`: the page shell;
	 * `inert`: a stylesheet or data file, checked but holding no script. */
	kind: 'code' | 'html' | 'inert';
	/** Constant module specifiers the file imports. */
	imports: string[];
};

// An ESTree or Svelte AST node. The index signature is `any` because the walker
// reads both node families generically; every access is guarded by `type`.
type N = { type: string; start?: number; end?: number; [key: string]: any };

// ---------------------------------------------------------------- vocabulary

/** Attributes that carry a URL, markup, a style, or an SVG animation target. */
const DANGEROUS_ATTRS = new Set([
	'href',
	'xlink:href',
	'src',
	'srcset',
	'imagesrcset',
	'action',
	'formaction',
	'data',
	'poster',
	'ping',
	'background',
	'cite',
	'codebase',
	'manifest',
	'content',
	'http-equiv',
	'srcdoc',
	'style',
	'longdesc',
	'lowsrc',
	'dynsrc',
	'usemap',
	'archive',
	'classid',
	'icon',
	'xml:base',
	'to',
	'from',
	'by',
	'values',
	'attributename'
]);

const ID_ATTRS = new Set([
	'id',
	'for',
	'aria-labelledby',
	'aria-describedby',
	'aria-controls',
	'aria-activedescendant',
	'aria-owns',
	'aria-details',
	'aria-errormessage'
]);

/** Elements that may not appear in a template at all. */
const BANNED_ELEMENTS = new Set(['script', 'style', 'iframe', 'frame', 'frameset', 'object', 'embed', 'base', 'portal', 'applet']);

/** Elements whose attributes must all be static. */
const STATIC_ONLY_ELEMENTS = new Set(['meta', 'link']);

/** Elements script may not create. */
const BANNED_CREATED_ELEMENTS = new Set([...BANNED_ELEMENTS, 'meta', 'link']);

/** Property / method names that put markup into the document. */
const RAW_HTML_STRINGS = new Set([
	'innerHTML',
	'outerHTML',
	'srcdoc',
	'insertAdjacentHTML',
	'setHTMLUnsafe',
	'parseHTMLUnsafe',
	'createContextualFragment',
	'DOMParser'
]);
const RAW_HTML_MEMBERS = new Set([...RAW_HTML_STRINGS, 'write', 'writeln']);

/** Property names whose write loads a URL, markup or a style (compared lowercased). */
const URL_WRITE_PROPS = new Set([
	'href',
	'src',
	'srcset',
	'imagesrcset',
	'action',
	'formaction',
	'data',
	'poster',
	'ping',
	'csstext',
	'srcdoc',
	'background',
	'cite',
	'codebase',
	'manifest',
	'content',
	'httpequiv',
	'longdesc',
	'lowsrc',
	'usemap',
	'archive',
	'classid',
	'style',
	'location'
]);

/** Names that are code execution or a way around the other rules, as an
 * identifier or as a member. */
const BANNED_NAMES = new Map<string, [string, string]>([
	['eval', ['no-code-exec', 'eval']],
	['Function', ['no-code-exec', 'the Function constructor']],
	['Reflect', ['no-code-exec', 'Reflect (writes and calls by computed name)']],
	['Proxy', ['no-code-exec', 'Proxy']],
	['importScripts', ['no-code-exec', 'importScripts']],
	['execScript', ['no-code-exec', 'execScript']],
	['serviceWorker', ['no-code-exec', 'service workers']],
	['DOMParser', ['no-raw-html', 'DOMParser']],
	['XSLTProcessor', ['no-raw-html', 'XSLTProcessor']],
	['CSSStyleSheet', ['no-style-sink', 'constructed stylesheets']],
	['WebAssembly', ['no-code-exec', 'WebAssembly']],
	['FontFace', ['no-style-sink', 'FontFace (loads a font from a URL)']],
	['KeyframeEffect', ['no-style-sink', 'KeyframeEffect (animates any style property)']],
	['createRawSnippet', ['no-raw-html', 'createRawSnippet renders its string as markup']]
]);

const REFLECTION_MEMBERS = new Set([
	'constructor',
	'prototype',
	'__proto__',
	'call',
	'apply',
	'bind',
	'defineProperty',
	'defineProperties',
	'getOwnPropertyDescriptor',
	'getOwnPropertyDescriptors',
	'setPrototypeOf',
	'__defineGetter__',
	'__defineSetter__',
	'__lookupGetter__',
	'__lookupSetter__'
]);

const STYLE_MEMBERS = new Set(['insertRule', 'replaceSync', 'adoptedStyleSheets', 'styleSheets', 'sheet', 'setProperty', 'attributeStyleMap', 'setKeyframes']);

/** CSS properties that can load a URL (compared lowercased, dashes removed). */
const URL_CSS_PROPS = new Set([
	'background',
	'backgroundimage',
	'borderimage',
	'borderimagesource',
	'content',
	'cursor',
	'filter',
	'liststyle',
	'liststyleimage',
	'mask',
	'maskimage',
	'webkitmaskimage',
	'offsetpath',
	'shapeoutside',
	'clippath',
	'src'
]);

/** Methods that are validated at the call, so they must only be called. */
const CALL_ONLY_MEMBERS = new Set([
	'setAttribute',
	'setAttributeNS',
	'toggleAttribute',
	'createElement',
	'createElementNS',
	'execCommand',
	'setTimeout',
	'setInterval'
]);

const BANNED_ATTRIBUTE_METHODS = new Set([
	'setAttributeNode',
	'setAttributeNodeNS',
	'setNamedItem',
	'setNamedItemNS',
	'createAttribute',
	'createAttributeNS',
	'getAttributeNode',
	'getAttributeNodeNS',
	'attributes',
	'getNamedItem',
	'getNamedItemNS'
]);

const GLOBAL_OBJECTS = new Set(['window', 'globalThis', 'self', 'document']);
const WINDOW_LIKE = new Set(['window', 'globalThis', 'self', 'document', 'top', 'parent', 'frames', 'opener']);
/** Member names that denote a window. These may only be the object of a
 * member access (no aliasing, no destructuring source, no computed key). */
const WINDOW_MEMBERS = new Set(['window', 'self', 'globalThis', 'defaultView', 'opener', 'contentWindow', 'frames']);
/** Also window-like as the object of `.open` / a computed key; not alias-checked
 * because `rect.top` and `node.parent` are ordinary data. */
const WINDOW_MEMBERS_ANY = new Set([...WINDOW_MEMBERS, 'top', 'parent']);
const CLASS_LIST_METHODS = new Set(['add', 'remove', 'toggle', 'replace']);
/** Members that may only be used as `obj.<name>.member`, so never destructured either. */
const DESTRUCTURE_ONLY_AS_MEMBER = new Set(['style', 'classList', 'attributeStyleMap', 'location']);
const SAFE_LOCATION_READS = new Set(['pathname', 'search', 'hash', 'origin', 'host', 'hostname', 'port', 'protocol', 'href']);
const EXEC_COMMANDS = new Set(['copy', 'cut', 'selectall']);
const BANNED_MODULES = /^@tauri-apps\/plugin-(shell|opener)(\/|$)/;
const BANNED_COMMANDS = /^plugin:(shell|opener)\|/;
const SCRIPT_URL = /(javascript|vbscript):|data:text\/html/i;

/** Wrappers that do not change which value an expression denotes. */
const TRANSPARENT = new Set([
	'TSAsExpression',
	'TSSatisfiesExpression',
	'TSNonNullExpression',
	'TSTypeAssertion',
	'TSInstantiationExpression',
	'ParenthesizedExpression',
	'ChainExpression'
]);

/** Keys that hold only TypeScript types (never executed), and type-only
 * declarations. Everything else is walked. */
const TYPE_KEYS = new Set(['typeAnnotation', 'returnType', 'typeParameters', 'typeArguments', 'superTypeParameters', 'superTypeArguments', 'implements']);
const TYPE_ONLY_NODES = new Set(['TSTypeAliasDeclaration', 'TSInterfaceDeclaration', 'TSDeclareFunction']);
/** Keys that are not part of the program: positions, comments, CSS. */
const SKIP_KEYS = new Set(['parent', 'metadata', 'loc', 'name_loc', 'leadingComments', 'trailingComments', 'comments', 'css']);

/** Template nodes that carry an attribute list. */
const ELEMENT_LIKE = new Set([
	'RegularElement',
	'SvelteElement',
	'Component',
	'SvelteComponent',
	'SvelteSelf',
	'SvelteBody',
	'SvelteWindow',
	'SvelteDocument',
	'SvelteBoundary',
	'SvelteFragment',
	'TitleElement',
	'SlotElement'
]);
const HTML_ELEMENT = new Set(['RegularElement', 'SvelteElement']);
const DYNAMIC_TEMPLATE_NODES = new Set([
	'ExpressionTag',
	'RenderTag',
	'HtmlTag',
	'AttachTag',
	'SpreadAttribute',
	'BindDirective',
	'ClassDirective',
	'StyleDirective',
	'OnDirective',
	'UseDirective',
	'TransitionDirective',
	'AnimateDirective'
]);

// ---------------------------------------------------------------- helpers

function isNode(value: unknown): value is N {
	return typeof value === 'object' && value !== null && typeof (value as N).type === 'string';
}

function lineOf(source: string, offset: number | undefined): number {
	if (offset === undefined) return 0;
	let line = 1;
	for (let i = 0; i < offset && i < source.length; i++) if (source.charCodeAt(i) === 10) line++;
	return line;
}

/** Strip wrappers that leave the value unchanged; `(0, x)` is `x`. */
function unwrap(node: N | null | undefined): N | undefined {
	let n = node ?? undefined;
	while (n) {
		if (TRANSPARENT.has(n.type)) n = n.expression as N;
		else if (n.type === 'SequenceExpression' && Array.isArray(n.expressions)) n = n.expressions[n.expressions.length - 1] as N;
		else break;
	}
	return n;
}

/** The constant string an expression always evaluates to, or undefined. Folds
 * `'a' + 'b'`, `` `a${'b'}` `` and ``String.raw`ab` ``. */
function constant(node: N | null | undefined): string | undefined {
	const n = unwrap(node);
	if (!n) return undefined;
	if (n.type === 'Literal') {
		const v = n.value;
		if (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean' || typeof v === 'bigint' || v === null) {
			return n.regex ? undefined : String(v);
		}
		return undefined;
	}
	if (n.type === 'TemplateLiteral') return templateConstant(n, 'cooked');
	if (n.type === 'TaggedTemplateExpression') {
		const tag = unwrap(n.tag);
		const isRaw =
			tag?.type === 'MemberExpression' &&
			!tag.computed &&
			unwrap(tag.object)?.type === 'Identifier' &&
			unwrap(tag.object)?.name === 'String' &&
			tag.property?.name === 'raw';
		return isRaw ? templateConstant(n.quasi as N, 'raw') : undefined;
	}
	if (n.type === 'BinaryExpression' && n.operator === '+') {
		const left = constant(n.left);
		const right = constant(n.right);
		return left !== undefined && right !== undefined ? left + right : undefined;
	}
	return undefined;
}

function templateConstant(n: N, which: 'cooked' | 'raw'): string | undefined {
	const quasis = (n.quasis ?? []) as N[];
	const exprs = (n.expressions ?? []) as N[];
	let out = '';
	for (let i = 0; i < quasis.length; i++) {
		const text = quasis[i]?.value?.[which];
		if (typeof text !== 'string') return undefined;
		out += text;
		if (i < exprs.length) {
			const part = constant(exprs[i]);
			if (part === undefined) return undefined;
			out += part;
		}
	}
	return out;
}

/** A member's property name, or null when it is computed from a non-constant. */
function memberName(m: N): string | null {
	if (!m.computed) {
		const p = m.property as N;
		if (p?.type === 'Identifier') return String(p.name);
		if (p?.type === 'PrivateIdentifier') return `#${String(p.name)}`;
		return null;
	}
	return constant(m.property) ?? null;
}

/** A property / method key's name, or null when computed from a non-constant. */
function keyName(p: N): string | null {
	const key = p.key as N | undefined;
	if (!key) return null;
	if (!p.computed) {
		if (key.type === 'Identifier') return String(key.name);
		if (key.type === 'PrivateIdentifier') return `#${String(key.name)}`;
		return constant(key) ?? null;
	}
	return constant(key) ?? null;
}

/** The leaf targets an assignment pattern writes to. */
function patternTargets(node: N | null | undefined, out: N[]): void {
	const p = unwrap(node);
	if (!p) return;
	switch (p.type) {
		case 'ArrayPattern':
			for (const element of (p.elements ?? []) as N[]) patternTargets(element, out);
			return;
		case 'ObjectPattern':
			for (const prop of (p.properties ?? []) as N[]) {
				patternTargets(prop.type === 'RestElement' ? (prop.argument as N) : (prop.value as N), out);
			}
			return;
		case 'RestElement':
			patternTargets(p.argument as N, out);
			return;
		case 'AssignmentPattern':
			patternTargets(p.left as N, out);
			return;
		default:
			out.push(p);
	}
}

/** Is this identifier in a name-only position (a property / key / label),
 * rather than a reference or a binding? */
function isNameOnly(parent: N | undefined, key: string): boolean {
	if (!parent) return false;
	switch (parent.type) {
		case 'MemberExpression':
			return key === 'property' && !parent.computed;
		case 'Property':
		case 'PropertyDefinition':
		case 'MethodDefinition':
		case 'AccessorProperty':
		case 'TSAbstractMethodDefinition':
		case 'TSAbstractPropertyDefinition':
			return key === 'key' && !parent.computed;
		case 'LabeledStatement':
		case 'BreakStatement':
		case 'ContinueStatement':
			return key === 'label';
		case 'ImportSpecifier':
			return key === 'imported';
		case 'ExportSpecifier':
			return key === 'exported';
		case 'MetaProperty':
			return true;
		case 'TSEnumMember':
			return key === 'id';
		default:
			return false;
	}
}

function isCallExpressionTo(expr: N | undefined, name: string): boolean {
	if (!expr) return false;
	if (expr.type === 'CallExpression') {
		const callee = expr.callee as N | undefined;
		return callee?.type === 'Identifier' && callee.name === name;
	}
	if (expr.type === 'ConditionalExpression') {
		const branch = (b: N | undefined) =>
			isCallExpressionTo(b, name) ||
			(b?.type === 'Identifier' && b.name === 'undefined') ||
			(b?.type === 'Literal' && b.value === null);
		const consequent = expr.consequent as N | undefined;
		const alternate = expr.alternate as N | undefined;
		return branch(consequent) && branch(alternate) && (isCallExpressionTo(consequent, name) || isCallExpressionTo(alternate, name));
	}
	return false;
}

/**
 * `resolve('/literal')` from `$app/paths`: SvelteKit's router-agnostic spelling
 * of a static in-app href (`/x` under the pathname router, `#/x` under the hash
 * router). Nothing but a string literal goes in, so it is as static as `"/x"`.
 */
function isStaticResolve(part: N): boolean {
	const expr = part.expression as N | undefined;
	if (expr?.type !== 'CallExpression') return false;
	const callee = expr.callee as N | undefined;
	const args = expr.arguments as N[] | undefined;
	return (
		callee?.type === 'Identifier' &&
		callee.name === 'resolve' &&
		args?.length === 1 &&
		args[0]?.type === 'Literal' &&
		typeof args[0].value === 'string' &&
		args[0].value.startsWith('/')
	);
}

/** Expression parts of an attribute value; [] when fully static. */
function expressionParts(value: unknown): N[] {
	if (value === true || value === undefined || value === null) return [];
	const parts = Array.isArray(value) ? value : [value];
	return parts.filter(isNode).filter((part) => part.type === 'ExpressionTag');
}

function staticText(value: unknown): string {
	if (value === true || value === undefined || value === null) return '';
	const parts = Array.isArray(value) ? value : [value];
	return parts
		.filter(isNode)
		.filter((p) => p.type === 'Text')
		.map((p) => String(p.data ?? ''))
		.join('');
}

function normalisePath(file: string): string {
	return file.replaceAll('\\', '/').replace(/^(\.\/|\/)+/, '');
}

// ---------------------------------------------------------------- the walk

type Ctx = {
	file: string;
	path: string;
	source: string;
	out: Finding[];
	ancestors: N[];
	/** Nodes written to: filled when the assignment is visited, before its children. */
	writes: Set<N>;
	/** Call / construct / tag targets, unwrapped: filled before the callee is visited. */
	callees: Set<N>;
	/** Every object (node, array, container) the walker entered. */
	visited: Set<object>;
	/** Constant module specifiers this file imports (for the test exemption). */
	imports: string[];
	nodes: number;
};

function report(ctx: Ctx, node: N | undefined, rule: string, message: string): void {
	ctx.out.push({ file: ctx.file, line: lineOf(ctx.source, node?.start), rule, message });
}

/** Visit every object reachable from `node`: typed nodes are checked, and
 * untyped containers (arrays, `Root.options`, `customElement` settings, ...)
 * are descended into all the same -- a container without a `type` must never
 * hide the code inside it. Only SKIP_KEYS / TYPE_KEYS subtrees and type-only
 * declarations are not walked. */
function walk(ctx: Ctx, node: unknown, parent: N | undefined, key: string): void {
	if (typeof node !== 'object' || node === null || ctx.visited.has(node)) return;
	ctx.visited.add(node);
	if (Array.isArray(node)) {
		for (const child of node) walk(ctx, child, parent, key);
		return;
	}
	if (!isNode(node)) {
		// An untyped container: keep the nearest typed parent, and a key that
		// never matches a name-only position (so identifiers count as references).
		for (const [k, value] of Object.entries(node)) {
			if (!SKIP_KEYS.has(k) && !TYPE_KEYS.has(k)) walk(ctx, value, parent, `${key}.${k}`);
		}
		return;
	}
	if (TYPE_ONLY_NODES.has(node.type)) return;
	ctx.nodes++;
	check(ctx, node, parent, key);
	ctx.ancestors.push(node);
	for (const [k, value] of Object.entries(node)) {
		if (!SKIP_KEYS.has(k) && !TYPE_KEYS.has(k)) walk(ctx, value, node, k);
	}
	ctx.ancestors.pop();
}

/** Test hook: every object reachable from the parsed component that the
 * walker did NOT visit, as paths. Reachability here is independent of the
 * walker: it only prunes the documented SKIP_KEYS / TYPE_KEYS subtrees and
 * type-only declarations, so any other unvisited object is a walker gap. */
export function unwalkedPaths(source: string): string[] {
	const ast = parse(source, { modern: true }) as unknown as N;
	const ctx = newCtx('x.svelte', source);
	walk(ctx, ast, undefined, '');
	const gaps: string[] = [];
	const seen = new Set<object>();
	const reach = (value: unknown, path: string) => {
		if (typeof value !== 'object' || value === null || seen.has(value)) return;
		seen.add(value);
		if (isNode(value) && TYPE_ONLY_NODES.has(value.type)) return;
		if (!ctx.visited.has(value)) gaps.push(path);
		for (const [k, child] of Object.entries(value)) {
			if (!SKIP_KEYS.has(k) && !TYPE_KEYS.has(k)) reach(child, `${path}.${k}`);
		}
	};
	reach(ast, 'root');
	return gaps;
}

function check(ctx: Ctx, node: N, parent: N | undefined, key: string): void {
	if (ctx.ancestors.some((a) => a.type === 'SvelteHead') && DYNAMIC_TEMPLATE_NODES.has(node.type)) {
		report(ctx, node, 'no-dynamic-head', '<svelte:head> content must be static');
	}
	if (ELEMENT_LIKE.has(node.type)) checkElement(ctx, node);
	switch (node.type) {
		case 'HtmlTag':
			report(ctx, node, 'no-html-tag', '{@html} is banned');
			return;
		case 'SvelteElement':
			report(ctx, node, 'no-svelte-element', '<svelte:element> is banned: a dynamic tag name defeats every per-element rule');
			return;
		case 'Identifier':
			if (!isNameOnly(parent, key)) checkIdentifier(ctx, node, parent, key);
			return;
		case 'MemberExpression':
			checkMember(ctx, node, parent, key);
			return;
		case 'Property':
		case 'PropertyDefinition':
		case 'MethodDefinition':
		case 'AccessorProperty':
			checkKey(ctx, node, parent);
			return;
		case 'BinaryExpression':
			if (node.operator === '+') checkString(ctx, node);
			return;
		case 'Literal':
		case 'TemplateLiteral':
		case 'TaggedTemplateExpression':
			checkString(ctx, node);
			if (node.type === 'TaggedTemplateExpression') ctx.callees.add(unwrap(node.tag) as N);
			return;
		case 'AssignmentExpression':
			checkWrites(ctx, node.left as N, node.right as N);
			return;
		case 'UpdateExpression':
			checkWrites(ctx, node.argument as N);
			return;
		case 'UnaryExpression':
			if (node.operator === 'delete') checkWrites(ctx, node.argument as N);
			return;
		case 'ForInStatement':
		case 'ForOfStatement':
			if ((node.left as N)?.type !== 'VariableDeclaration') checkWrites(ctx, node.left as N);
			return;
		case 'CallExpression':
		case 'NewExpression':
			checkCall(ctx, node);
			return;
		case 'ImportExpression':
			if (constant(node.source) === undefined) report(ctx, node, 'no-code-exec', 'import() of a non-constant module');
			else checkModule(ctx, node, constant(node.source));
			return;
		case 'ImportDeclaration':
		case 'ExportNamedDeclaration':
		case 'ExportAllDeclaration':
			if (node.source) checkModule(ctx, node, constant(node.source));
			return;
		case 'TSImportEqualsDeclaration': {
			const ref = node.moduleReference as N | undefined;
			if (ref?.type === 'TSExternalModuleReference') checkModule(ctx, node, constant(ref.expression));
			return;
		}
		case 'WithStatement':
			report(ctx, node, 'no-with', 'with statement');
			return;
	}
}

function checkModule(ctx: Ctx, node: N, source: string | undefined): void {
	if (source !== undefined) ctx.imports.push(source);
	if (source !== undefined && BANNED_MODULES.test(source)) {
		report(ctx, node, 'no-navigation', `${source}: links open only through the open_external command`);
	}
}

// ----- template

function checkElement(ctx: Ctx, element: N): void {
	const attributes = Array.isArray(element.attributes) ? (element.attributes as N[]) : [];
	const elementName = String(element.name ?? '').toLowerCase();
	const html = HTML_ELEMENT.has(element.type);
	if (element.type === 'RegularElement' && BANNED_ELEMENTS.has(elementName)) {
		report(ctx, element, 'no-banned-element', `<${elementName}> is banned in templates`);
	}
	for (const attr of attributes) {
		if (attr.type === 'SpreadAttribute') {
			report(ctx, attr, 'no-spread', 'no {...spread} attributes or props');
			continue;
		}
		if (attr.type === 'BindDirective' && ['innerhtml', 'outerhtml'].includes(String(attr.name).toLowerCase())) {
			report(ctx, attr, 'no-markup-binding', `bind:${String(attr.name)} renders its value as markup (use bind:textContent)`);
			continue;
		}
		if (attr.type === 'StyleDirective') {
			report(ctx, attr, 'no-dynamic-style', 'no style: directives (CSP style-src self; use a class)');
			continue;
		}
		if (attr.type !== 'Attribute') continue;
		const name = String(attr.name).toLowerCase();
		const dynamic = expressionParts(attr.value);
		if (name.startsWith('on') && dynamic.length === 0 && attr.value !== true) {
			report(ctx, attr, 'no-inline-handler', `string event handler "${name}"`);
			continue;
		}
		if (!html) continue;
		if (STATIC_ONLY_ELEMENTS.has(elementName) && dynamic.length > 0) {
			report(ctx, attr, 'no-dynamic-meta', `dynamic "${name}" on <${elementName}> (a refresh or preload can navigate or fetch)`);
		} else if (DANGEROUS_ATTRS.has(name) && dynamic.length > 0 && !(name === 'href' && elementName === 'a' && dynamic.every(isStaticResolve))) {
			report(ctx, attr, 'no-dynamic-url-or-style', `dynamic value in "${name}"`);
		} else if (DANGEROUS_ATTRS.has(name) && SCRIPT_URL.test(staticText(attr.value).replace(/[\s\u0000-\u001f]/g, ''))) {
			report(ctx, attr, 'no-script-url', `script URL in "${name}"`);
		} else if (elementName === 'meta' && name === 'http-equiv' && staticText(attr.value).trim().toLowerCase() === 'refresh') {
			report(ctx, attr, 'no-meta-refresh', '<meta http-equiv="refresh"> navigates the window');
		} else if (elementName === 'link' && (name === 'href' || name === 'imagesrcset') && !isLocalUrl(staticText(attr.value))) {
			report(ctx, attr, 'no-remote-link', `<link ${name}> must be a same-origin path`);
		} else if (name === 'class' && dynamic.some((part) => !isCallExpressionTo(part.expression as N, 'cls'))) {
			report(ctx, attr, 'no-dynamic-class', 'dynamic class: use class:name={cond} or cls(...)');
		} else if (ID_ATTRS.has(name) && dynamic.some((part) => !isCallExpressionTo(part.expression as N, 'domId'))) {
			report(ctx, attr, 'no-dynamic-id', `dynamic "${name}": build it with domId(...)`);
		}
	}
}

// ----- script

function checkIdentifier(ctx: Ctx, id: N, parent: N | undefined, key: string): void {
	const name = String(id.name);
	const banned = BANNED_NAMES.get(name);
	if (banned) {
		report(ctx, id, banned[0], banned[1]);
		return;
	}
	if (name === 'open') {
		// A common word (a dialog's `open` prop, a row's `open()` handler), so
		// only an UNRESOLVED `open` -- the global window.open -- is a finding.
		if (!declaredInScope(ctx, name)) {
			report(ctx, id, 'no-navigation', '"open" here is window.open: links open only through the open_external command');
		}
		return;
	}
	if (name === 'location') {
		checkLocation(ctx, id, parent, key);
		return;
	}
	if (GLOBAL_OBJECTS.has(name)) {
		const asObject = parent?.type === 'MemberExpression' && key === 'object' && memberName(parent) !== null;
		const asTypeof = parent?.type === 'UnaryExpression' && parent.operator === 'typeof';
		if (!asObject && !asTypeof) report(ctx, id, 'no-global-alias', `${name} used other than as obj.member (aliasing, computed access)`);
		return;
	}
	if ((name === 'setTimeout' || name === 'setInterval') && !ctx.callees.has(id)) {
		report(ctx, id, 'no-code-exec', `${name} referenced without being called`);
		return;
	}
	if ((name === 'Worker' || name === 'SharedWorker') && !(parent?.type === 'NewExpression' && key === 'callee')) {
		report(ctx, id, 'no-code-exec', `${name} other than new ${name}(constant URL)`);
	}
}

function bindingNames(pattern: N | null | undefined): string[] {
	const leaves: N[] = [];
	patternTargets(pattern, leaves);
	return leaves.filter((n) => n.type === 'Identifier').map((n) => String(n.name));
}

/** Names a statement list declares in its own scope (not nested `var`s:
 * missing one makes the check stricter, never looser). */
function statementBindings(statements: N[]): string[] {
	const names: string[] = [];
	for (const raw of statements) {
		const s = raw?.type === 'ExportNamedDeclaration' || raw?.type === 'ExportDefaultDeclaration' ? (raw.declaration as N) : raw;
		if (!s) continue;
		if (s.type === 'VariableDeclaration') for (const d of (s.declarations ?? []) as N[]) names.push(...bindingNames(d.id as N));
		else if ((s.type === 'FunctionDeclaration' || s.type === 'ClassDeclaration') && s.id) names.push(String(s.id.name));
		else if (s.type === 'ImportDeclaration') for (const spec of (s.specifiers ?? []) as N[]) names.push(String(spec.local?.name));
	}
	return names;
}

/** Does an enclosing scope of the node being checked declare `name`? A small
 * resolver over the ancestor chain: blocks, functions, catch, for, classes,
 * and the Svelte template scopes (component script, snippet, each, @const). */
function declaredInScope(ctx: Ctx, name: string): boolean {
	for (const a of ctx.ancestors) {
		let names: string[] = [];
		switch (a.type) {
			case 'Program':
			case 'BlockStatement':
			case 'StaticBlock':
				names = statementBindings((a.body ?? []) as N[]);
				break;
			case 'SwitchCase':
				names = statementBindings((a.consequent ?? []) as N[]);
				break;
			case 'FunctionDeclaration':
			case 'FunctionExpression':
			case 'ArrowFunctionExpression':
				names = ((a.params ?? []) as N[]).flatMap((p) => bindingNames(p.type === 'TSParameterProperty' ? (p.parameter as N) : p));
				if (a.type === 'FunctionExpression' && a.id) names.push(String(a.id.name));
				break;
			case 'ClassExpression':
				if (a.id) names = [String(a.id.name)];
				break;
			case 'CatchClause':
				names = bindingNames(a.param as N);
				break;
			case 'ForStatement':
			case 'ForInStatement':
			case 'ForOfStatement': {
				const decl = (a.type === 'ForStatement' ? a.init : a.left) as N | undefined;
				if (decl?.type === 'VariableDeclaration') names = statementBindings([decl]);
				break;
			}
			case 'Root':
				names = [
					...statementBindings((a.instance?.content?.body ?? []) as N[]),
					...statementBindings((a.module?.content?.body ?? []) as N[])
				];
				break;
			case 'SnippetBlock':
				names = ((a.parameters ?? []) as N[]).flatMap((p) => bindingNames(p));
				break;
			case 'EachBlock':
				names = bindingNames(a.context as N);
				if (typeof a.index === 'string') names.push(a.index);
				break;
			case 'AwaitBlock':
				names = [...bindingNames(a.value as N), ...bindingNames(a.error as N)];
				break;
			case 'Fragment':
				names = ((a.nodes ?? []) as N[]).filter((n) => n.type === 'ConstTag').flatMap((n) => statementBindings([n.declaration as N]));
				break;
		}
		if (names.includes(name)) return true;
	}
	return false;
}

/** `location` / `x.location` may only be read for one of a few fields. */
function checkLocation(ctx: Ctx, node: N, parent: N | undefined, key: string): void {
	const ok =
		parent?.type === 'MemberExpression' &&
		key === 'object' &&
		SAFE_LOCATION_READS.has(memberName(parent) ?? '') &&
		!ctx.writes.has(parent) &&
		!ctx.callees.has(parent);
	if (!ok) report(ctx, node, 'no-navigation', 'location: only reading pathname/search/hash/origin/host/hostname/port/protocol/href is allowed');
}

function checkMember(ctx: Ctx, m: N, parent: N | undefined, key: string): void {
	const name = memberName(m);
	const object = unwrap(m.object);
	if (name === null) {
		if (ctx.callees.has(m)) report(ctx, m, 'no-computed-call', 'calling obj[expr] with a non-constant key');
		if (isWindowLike(object, WINDOW_MEMBERS_ANY)) report(ctx, m, 'no-global-alias', 'window[expr] with a non-constant key');
		return;
	}
	if (RAW_HTML_MEMBERS.has(name)) {
		report(ctx, m, 'no-raw-html', `${name} is a raw-HTML sink`);
		return;
	}
	const banned = BANNED_NAMES.get(name);
	if (banned) {
		report(ctx, m, banned[0], banned[1]);
		return;
	}
	if (REFLECTION_MEMBERS.has(name)) {
		report(ctx, m, 'no-reflection', `.${name}`);
		return;
	}
	if (WINDOW_MEMBERS.has(name)) {
		// `globalThis.window`, `document.defaultView`: a window, so only `x.member`.
		const asObject = parent?.type === 'MemberExpression' && key === 'object' && memberName(parent) !== null;
		const asTypeof = parent?.type === 'UnaryExpression' && parent.operator === 'typeof';
		if (!asObject && !asTypeof) report(ctx, m, 'no-global-alias', `.${name} is a window: use it only as .${name}.member`);
		return;
	}
	if (name === 'style' || name === 'classList') {
		// Only `el.style.<prop>` / `el.classList.<method>`: never aliased, passed
		// (`Object.assign(el.style, ...)`), destructured or assigned, so every
		// write to them goes through the checks on that one member.
		const asObject = parent?.type === 'MemberExpression' && key === 'object' && memberName(parent) !== null;
		if (!asObject || ctx.writes.has(m)) {
			report(ctx, m, name === 'style' ? 'no-style-sink' : 'no-dynamic-class', `.${name} used other than as .${name}.member`);
		}
		return;
	}
	if (name === 'navigate') {
		report(ctx, m, 'no-navigation', '.navigate(): links open only through the open_external command');
		return;
	}
	if (STYLE_MEMBERS.has(name)) {
		if (!isSanctionedStyleWrite(ctx, m, parent, key)) report(ctx, m, 'no-style-sink', `.${name}: the only style write is cssHeight in src/lib/dom.ts`);
		return;
	}
	if (BANNED_ATTRIBUTE_METHODS.has(name)) {
		report(ctx, m, 'no-attribute-sink', `.${name}: set attributes only with setAttribute and a constant, harmless name`);
		return;
	}
	if (CALL_ONLY_MEMBERS.has(name) && !ctx.callees.has(m)) {
		report(ctx, m, name.startsWith('set') && name.includes('Attribute') ? 'no-attribute-sink' : 'no-code-exec', `.${name} referenced without being called`);
		return;
	}
	if (name === 'open' && (ctx.callees.has(m) || isWindowLike(object, WINDOW_MEMBERS_ANY))) {
		report(ctx, m, 'no-navigation', '.open(): links open only through the open_external command');
		return;
	}
	if (name === 'assign' && object?.type === 'Identifier' && object.name === 'Object' && !ctx.callees.has(m)) {
		report(ctx, m, 'no-reflection', 'Object.assign referenced without being called');
		return;
	}
	if (name === 'location') checkLocation(ctx, m, parent, key);
	if (name === 'Worker' || name === 'SharedWorker') report(ctx, m, 'no-code-exec', `.${name}`);
}

/** `window` / `globalThis` / ... as an identifier, or a member with a window name. */
function isWindowLike(node: N | undefined, members: ReadonlySet<string>): boolean {
	if (!node) return false;
	if (node.type === 'Identifier') return WINDOW_LIKE.has(String(node.name));
	return node.type === 'MemberExpression' && members.has(memberName(node) ?? '');
}

/** A constant string, or a `cls(...)` call (the fixed class vocabulary). */
function isClassValue(node: N | undefined): boolean {
	return node !== undefined && (constant(node) !== undefined || isCallExpressionTo(unwrap(node), 'cls'));
}

/** The ONE sanctioned style write: `node.style.setProperty('height', ...)`
 * inside `function cssHeight` in src/lib/dom.ts. Exact file, function and
 * call shape; anything else is a finding. */
function isSanctionedStyleWrite(ctx: Ctx, m: N, parent: N | undefined, key: string): boolean {
	if (ctx.path !== 'src/lib/dom.ts' || memberName(m) !== 'setProperty' || m.computed) return false;
	const style = m.object as N;
	const isNodeStyle =
		style?.type === 'MemberExpression' &&
		!style.computed &&
		style.property?.name === 'style' &&
		style.object?.type === 'Identifier' &&
		style.object.name === 'node';
	const isCall = parent?.type === 'CallExpression' && key === 'callee' && parent.arguments?.length === 2;
	const isHeight = isCall && parent.arguments[0]?.type === 'Literal' && parent.arguments[0].value === 'height';
	const inCssHeight = ctx.ancestors.some((a) => a.type === 'FunctionDeclaration' && a.id?.name === 'cssHeight');
	return isNodeStyle && isCall && isHeight && inCssHeight;
}

function checkKey(ctx: Ctx, p: N, parent: N | undefined): void {
	const name = keyName(p);
	if (name === null) return; // a computed key on a fresh object / class: not a DOM node
	if (RAW_HTML_STRINGS.has(name)) report(ctx, p, 'no-raw-html', `key "${name}" names a raw-HTML sink`);
	else if (parent?.type === 'ObjectPattern' && (DESTRUCTURE_ONLY_AS_MEMBER.has(name) || WINDOW_MEMBERS.has(name))) {
		// `const { style } = el` aliases what the member rules only allow as `el.style.x`.
		report(ctx, p, 'no-global-alias', `destructuring "${name}": use it only as obj.${name}.member`);
	}
	else if (name === '__proto__' && p.type === 'Property') report(ctx, p, 'no-reflection', '__proto__ key');
}

function checkString(ctx: Ctx, node: N): void {
	const value = constant(node);
	if (value === undefined) return;
	if (RAW_HTML_STRINGS.has(value)) report(ctx, node, 'no-raw-html', `the string "${value}" names a raw-HTML sink`);
	else if (BANNED_COMMANDS.test(value)) report(ctx, node, 'no-navigation', `${value}: links open only through the open_external command`);
}

function checkWrites(ctx: Ctx, left: N, right?: N): void {
	const targets: N[] = [];
	patternTargets(left, targets);
	// The written value is known only for a plain `target = value`.
	const value = unwrap(left)?.type === 'MemberExpression' ? right : undefined;
	for (const target of targets) {
		ctx.writes.add(target);
		if (target.type !== 'MemberExpression') continue;
		const name = memberName(target);
		if (name === null) {
			report(ctx, target, 'no-computed-write', 'writing obj[expr] with a non-constant key (use a Map or an object literal)');
			continue;
		}
		const object = unwrap(target.object);
		const lower = name.toLowerCase();
		if (object?.type === 'MemberExpression' && memberName(object) === 'style') {
			report(ctx, target, 'no-style-sink', `writing .style.${name}: the only style write is cssHeight in src/lib/dom.ts`);
		} else if (lower === 'classname' || (object?.type === 'MemberExpression' && memberName(object) === 'classList')) {
			if (!isClassValue(value)) report(ctx, target, 'no-dynamic-class', `writing .${name} other than a constant or cls(...)`);
		} else if (lower === 'baseval' || lower === 'animval') {
			report(ctx, target, 'no-url-sink', `writing .${name} (an SVG animated value, e.g. href.baseVal)`);
		} else if (URL_WRITE_PROPS.has(lower)) {
			report(ctx, target, 'no-url-sink', `writing .${name}`);
		}
	}
}

function checkCall(ctx: Ctx, call: N): void {
	const callee = unwrap(call.callee);
	if (!callee) return;
	ctx.callees.add(callee);
	const args = (call.arguments ?? []) as N[];
	const name = callee.type === 'Identifier' ? String(callee.name) : callee.type === 'MemberExpression' ? memberName(callee) : null;
	if (name === null) return;

	if (name === 'setTimeout' || name === 'setInterval') {
		const first = unwrap(args[0]);
		if (first?.type !== 'ArrowFunctionExpression' && first?.type !== 'FunctionExpression') {
			report(ctx, call, 'no-code-exec', `${name}: the first argument must be a function expression (a string is eval)`);
		}
		return;
	}
	if (call.type === 'NewExpression' && callee.type === 'Identifier' && (name === 'Worker' || name === 'SharedWorker')) {
		if (constant(args[0]) === undefined) report(ctx, call, 'no-code-exec', `new ${name} with a non-constant URL`);
		return;
	}
	if (call.type === 'NewExpression' && callee.type === 'Identifier' && name === 'Audio') {
		if (args.length > 0 && constant(args[0]) === undefined) report(ctx, call, 'no-url-sink', 'new Audio with a non-constant URL');
		return;
	}
	if (callee.type !== 'MemberExpression') return;

	const owner = unwrap(callee.object);
	if (CLASS_LIST_METHODS.has(name) && owner?.type === 'MemberExpression' && memberName(owner) === 'classList') {
		const names = name === 'toggle' ? args.slice(0, 1) : args;
		if (!names.every((a) => isClassValue(a))) report(ctx, call, 'no-dynamic-class', `classList.${name} with a value that is not a constant or cls(...)`);
		return;
	}
	if (name === 'animate') {
		if (!isHarmlessKeyframes(args[0])) report(ctx, call, 'no-style-sink', '.animate() keyframes must be written out, with no URL-capable property');
		return;
	}

	if (name === 'setAttribute' || name === 'setAttributeNS' || name === 'toggleAttribute') {
		const nameArg = name === 'setAttributeNS' ? args[1] : args[0];
		const valueArg = name === 'setAttributeNS' ? args[2] : args[1];
		const attr = constant(nameArg)?.toLowerCase();
		if (attr === undefined) {
			report(ctx, call, 'no-attribute-sink', `${name} with a non-constant attribute name`);
			return;
		}
		const local = attr.includes(':') ? attr.slice(attr.indexOf(':') + 1) : attr;
		if ([attr, local].some((a) => DANGEROUS_ATTRS.has(a) || a.startsWith('on'))) {
			report(ctx, call, 'no-attribute-sink', `${name}("${attr}"): a URL / markup / style / handler attribute`);
		} else if (name !== 'toggleAttribute' && (local === 'class' || ID_ATTRS.has(local)) && constant(valueArg) === undefined) {
			report(ctx, call, 'no-attribute-sink', `${name}("${attr}") with a non-constant value (use the template, cls() / domId())`);
		}
		return;
	}
	if (name === 'createElement' || name === 'createElementNS') {
		const tag = constant(name === 'createElementNS' ? args[1] : args[0])?.toLowerCase();
		const local = tag?.includes(':') ? tag.slice(tag.indexOf(':') + 1) : tag;
		if (local === undefined) report(ctx, call, 'no-element-sink', `${name} with a non-constant tag name`);
		else if (BANNED_CREATED_ELEMENTS.has(local)) report(ctx, call, 'no-element-sink', `${name}("${local}")`);
		return;
	}
	if (name === 'execCommand') {
		const command = constant(args[0])?.toLowerCase();
		if (command === undefined || !EXEC_COMMANDS.has(command)) report(ctx, call, 'no-raw-html', 'execCommand other than copy / cut / selectAll');
		return;
	}
	if (name === 'assign') {
		const object = unwrap(callee.object);
		if (object?.type === 'Identifier' && object.name === 'Object' && !isHarmlessAssign(args)) {
			report(ctx, call, 'no-reflection', 'Object.assign onto an existing object with keys that are not written out and harmless');
		}
	}
}

/** `Object.assign(target, ...sources)` is a computed write unless the target
 * is a fresh object literal, or every source is an object literal whose keys
 * are written out and none of them is a sink. */
function isHarmlessAssign(args: N[]): boolean {
	const target = unwrap(args[0]);
	if (target?.type === 'ObjectExpression') return true;
	if (target?.type === 'MemberExpression' && ['style', 'attributeStyleMap', 'classList', 'dataset'].includes(memberName(target) ?? '')) return false;
	return args.slice(1).every((arg) => {
		const source = unwrap(arg);
		if (source?.type !== 'ObjectExpression') return false;
		return ((source.properties ?? []) as N[]).every((p) => {
			if (p.type !== 'Property') return false;
			const name = keyName(p);
			if (name === null) return false;
			const lower = name.toLowerCase();
			return !RAW_HTML_MEMBERS.has(name) && !URL_WRITE_PROPS.has(lower) && !lower.startsWith('on') && !REFLECTION_MEMBERS.has(name);
		});
	});
}

/** `.animate(keyframes)`: an object or array of objects written out, with
 * constant keys and none that can load a URL. */
function isHarmlessKeyframes(arg: N | undefined): boolean {
	const kf = unwrap(arg);
	const frames = kf?.type === 'ArrayExpression' ? ((kf.elements ?? []) as N[]).map((e) => unwrap(e)) : [kf];
	return frames.every((frame) => {
		if (frame?.type !== 'ObjectExpression') return false;
		return ((frame.properties ?? []) as N[]).every((p) => {
			const name = p.type === 'Property' ? keyName(p) : null;
			return name !== null && !URL_CSS_PROPS.has(name.toLowerCase().replaceAll('-', ''));
		});
	});
}

// ---------------------------------------------------------------- CSS, HTML, SVG and data files

/** A same-origin relative path or a `data:` URL; no scheme, no `//` host. */
function isLocalUrl(raw: string): boolean {
	const t = raw.trim();
	if (/^data:/i.test(t)) return true;
	if (/^[a-z][a-z0-9+.-]*:/i.test(t)) return false;
	return !/^[\\/]{2}/.test(t);
}

/** CSS escapes decoded (`\75rl(` is `url(`), so they cannot hide a URL. */
function decodeCssEscapes(value: string): string {
	return value
		.replace(/\\([0-9a-f]{1,6})[ \t\n\f\r]?/gi, (_m, hex: string) => String.fromCodePoint(Math.min(parseInt(hex, 16), 0x10ffff) || 0xfffd))
		.replace(/\\(.)/g, '$1');
}

function checkCssValue(ctx: Ctx, node: N, value: string): void {
	const decoded = decodeCssEscapes(value);
	for (const m of decoded.matchAll(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^)]*))\s*\)/gi)) {
		const target = m[1] ?? m[2] ?? m[3] ?? '';
		if (!isLocalUrl(target)) report(ctx, node, 'no-remote-css', `url(${target.trim()}) is not a same-origin path or data: URL`);
	}
	for (const m of decoded.matchAll(/"([^"]*)"|'([^']*)'/g)) {
		const text = m[1] ?? m[2] ?? '';
		if (/^\s*([a-z][a-z0-9+.-]*:|[\\/]{2})/i.test(text) && !/^\s*data:/i.test(text)) {
			report(ctx, node, 'no-remote-css', `string "${text.trim()}" looks like a remote URL (image-set / src())`);
		}
	}
	if (/javascript:|expression\s*\(/i.test(decoded)) report(ctx, node, 'no-remote-css', 'script in CSS');
}

/** Walk a CSS AST (a file, or a component's <style>): no `@import`, no remote
 * or script URL, no `behavior` / `-moz-binding`. */
function checkCss(ctx: Ctx, node: unknown): void {
	if (typeof node !== 'object' || node === null) return;
	if (Array.isArray(node)) {
		for (const child of node) checkCss(ctx, child);
		return;
	}
	const n = node as N;
	if (n.type) ctx.nodes++;
	if (n.type === 'Atrule') {
		if (String(n.name).toLowerCase() === 'import') report(ctx, n, 'no-remote-css', '@import');
		checkCssValue(ctx, n, String(n.prelude ?? ''));
	} else if (n.type === 'Declaration') {
		const property = String(n.property).toLowerCase();
		if (property === 'behavior' || property === '-moz-binding') report(ctx, n, 'no-remote-css', property);
		checkCssValue(ctx, n, String(n.value ?? ''));
	}
	for (const [k, value] of Object.entries(n)) {
		if (k !== 'metadata' && k !== 'loc' && typeof value === 'object') checkCss(ctx, value);
	}
}

function lintCssReport(file: string, source: string): LintReport {
	let ast: N;
	try {
		ast = parseCss(source) as unknown as N;
	} catch (error) {
		return parseFailure(file, error);
	}
	const ctx = newCtx(file, source);
	checkCss(ctx, ast);
	return finish(ctx, ast.type, 'inert');
}

/** Attributes in the HTML shell that must hold a same-origin path. */
const SHELL_URL_ATTRS = new Set(
	[...DANGEROUS_ATTRS].filter((a) => !['content', 'http-equiv', 'style', 'to', 'from', 'by', 'values', 'attributename'].includes(a))
);
const ASSETS = '%sveltekit.assets%/';

/** `src/app.html`, the page shell and the CSP's host page: plain elements
 * only; the one kind of script is an empty `<script src="%sveltekit.assets%/...">`;
 * no `on*`, no style attribute or element, no http-equiv, no remote URL. */
function lintAppHtmlReport(file: string, source: string): LintReport {
	let ast: N;
	try {
		ast = parse(source, { modern: true }) as unknown as N;
	} catch (error) {
		return parseFailure(file, error);
	}
	const ctx = newCtx(file, source);
	const visit = (node: unknown): void => {
		if (typeof node !== 'object' || node === null) return;
		if (Array.isArray(node)) {
			node.forEach(visit);
			return;
		}
		const n = node as N;
		if (n.type) ctx.nodes++;
		if (n.type && !['Root', 'Fragment', 'RegularElement', 'Text', 'Comment', 'Attribute'].includes(n.type)) {
			report(ctx, n, 'no-dynamic-html', `${n.type} in the HTML shell`);
		}
		if (n.type === 'RegularElement') checkShellElement(ctx, n);
		for (const [k, value] of Object.entries(n)) if (!SKIP_KEYS.has(k) && typeof value === 'object') visit(value);
	};
	visit(ast);
	return finish(ctx, ast.type, 'html');
}

function checkShellElement(ctx: Ctx, n: N): void {
	const name = String(n.name).toLowerCase();
	const attrs = (n.attributes ?? []) as N[];
	if (name === 'script') {
		const only = attrs.length === 1 && attrs[0]?.type === 'Attribute' && attrs[0].name === 'src' ? staticText(attrs[0].value) : '';
		const empty = ((n.fragment?.nodes ?? []) as N[]).every((c) => c.type === 'Text' && String(c.data).trim() === '');
		if (!only.startsWith(ASSETS) || !empty) report(ctx, n, 'no-inline-script', 'the only script is an empty <script src="%sveltekit.assets%/...">');
	} else if (BANNED_ELEMENTS.has(name)) {
		report(ctx, n, 'no-banned-element', `<${name}> in the HTML shell`);
	}
	for (const attr of attrs) {
		if (attr.type !== 'Attribute') {
			report(ctx, attr, 'no-dynamic-html', `${attr.type} in the HTML shell`);
			continue;
		}
		const an = String(attr.name).toLowerCase();
		const text = staticText(attr.value);
		if (expressionParts(attr.value).length > 0) report(ctx, attr, 'no-dynamic-html', `dynamic "${an}"`);
		if (an.startsWith('on') || an === 'style') report(ctx, attr, 'no-inline-handler', `"${an}" in the HTML shell`);
		if (name === 'meta' && an === 'http-equiv') report(ctx, attr, 'no-meta-refresh', 'http-equiv in the HTML shell');
		if (SCRIPT_URL.test(text.replace(/[\s\u0000-\u001f]/g, ''))) {
			report(ctx, attr, 'no-script-url', `script URL in "${an}"`);
		} else if (SHELL_URL_ATTRS.has(an) && !(text.startsWith(ASSETS) || (isLocalUrl(text) && !/^\s*data:/i.test(text)))) {
			report(ctx, attr, 'no-remote-link', `"${an}" must be a same-origin path`);
		}
	}
}

/** An SVG asset can carry script. Fail-closed text check: any of these, even
 * in a comment, fails the file. */
function lintSvgReport(file: string, source: string): LintReport {
	const ctx = newCtx(file, source);
	ctx.nodes = 1;
	const bad = /<script|<foreignObject|\bon[a-z]+\s*=|javascript:|&#|\bhref\s*=\s*["']?\s*([a-z][a-z0-9+.-]*:|\/\/)/gi;
	for (const m of source.matchAll(bad)) report(ctx, { type: 'svg', start: m.index }, 'no-active-svg', `"${m[0]}" in an SVG asset`);
	return finish(ctx, 'SVG', 'inert');
}

/** JSON / JSON Lines: data, not code; it must at least parse as what it claims. */
function lintJsonReport(file: string, source: string): LintReport {
	const lines = file.endsWith('.jsonl') ? source.split('\n').filter((l) => l.trim() !== '') : [source];
	try {
		for (const line of lines) JSON.parse(line);
	} catch (error) {
		return parseFailure(file, error);
	}
	return { file, findings: [], root: 'JSON', nodes: lines.length, kind: 'inert', imports: [] };
}

/** The bundled fonts (TAURI_UI_DESIGN.md 5.1): binary WOFF2 files and their
 * licence text, accepted ONLY directly under `static/fonts/`. Fonts hold no
 * script the WebView runs, but a file must still be what its name says: a
 * .woff2 must begin with the WOFF2 signature `wOF2`, and the one .txt must be
 * the SIL OFL text. `null` means "not a font path" (the caller falls through
 * to the unknown-file-type failure). */
const FONT_FILE = /^static\/fonts\/[A-Za-z0-9][A-Za-z0-9._-]*\.woff2$/;
function lintFontReport(file: string, normalised: string, source: string): LintReport | null {
	// Relative to the app root; a glob from inside src/ spells it `../../../static/...`.
	const path = normalised.replace(/^(\.\.\/)+/, '');
	if (FONT_FILE.test(path)) {
		if (!source.startsWith('wOF2')) return parseFailure(file, 'not a WOFF2 font (no wOF2 signature)');
		return { file, findings: [], root: 'WOFF2', nodes: 1, kind: 'inert', imports: [] };
	}
	if (path === 'static/fonts/OFL.txt') {
		if (!source.includes('SIL Open Font License')) return parseFailure(file, 'static/fonts/OFL.txt is not the SIL Open Font License text');
		return { file, findings: [], root: 'LicenseText', nodes: 1, kind: 'inert', imports: [] };
	}
	return null;
}

// ---------------------------------------------------------------- entry points

function newCtx(file: string, source: string): Ctx {
	return { file, path: normalisePath(file), source, out: [], ancestors: [], writes: new Set(), callees: new Set(), visited: new Set(), imports: [], nodes: 0 };
}

function finish(ctx: Ctx, root: string | null, kind: LintReport['kind'] = 'code'): LintReport {
	const seen = new Set<string>();
	const findings = ctx.out
		.filter((f) => {
			const k = `${f.line}:${f.rule}`;
			if (seen.has(k)) return false;
			seen.add(k);
			return true;
		})
		.sort((a, b) => a.line - b.line);
	return { file: ctx.file, findings, root, nodes: ctx.nodes, kind, imports: ctx.imports };
}

function parseFailure(file: string, error: unknown): LintReport {
	return { file, findings: [{ file, line: 0, rule: 'parse', message: `could not parse: ${String(error)}` }], root: null, nodes: 0, kind: 'code', imports: [] };
}

/** Lint a `.svelte` component. */
export function lintSvelteReport(file: string, source: string): LintReport {
	let ast: N;
	try {
		ast = parse(source, { modern: true }) as unknown as N;
	} catch (error) {
		return parseFailure(file, error);
	}
	const ctx = newCtx(file, source);
	walk(ctx, ast, undefined, '');
	if (ast.css) checkCss(ctx, ast.css);
	return finish(ctx, ast.type);
}

/** Lint a `.ts` / `.svelte.ts` / `.js` / `.mjs` module: parsed by the
 * compiler's own script parser as the body of a `<script module>`.
 *
 * The compiler ends a script at the first `</script`, so each one is first
 * rewritten to the SAME-LENGTH `<\/scrip`. That sequence can only occur inside
 * a string, template, comment or regex class -- where `<\/` means `</` -- so
 * the program's structure and every offset are unchanged; in any other place
 * it was already a syntax error and still is. The result is then checked to
 * be exactly one module script and nothing else, so no part of the file can
 * end up read as template text. */
export function lintScriptReport(file: string, source: string): LintReport {
	const lang = /\.(c|m)?tsx?$/.test(file) ? ' lang="ts"' : '';
	const open = `<script module${lang}>`;
	const body = source.replace(/<\/script/gi, (m) => `<\\/${m.slice(2, 7)}`);
	const wrapped = `${open}${body}</script>`;
	let ast: N;
	try {
		ast = parse(wrapped, { modern: true }) as unknown as N;
	} catch (error) {
		return parseFailure(file, error);
	}
	const program = ast.module?.content as N | undefined;
	const stray = ((ast.fragment?.nodes ?? []) as N[]).some((n) => !(n.type === 'Text' && String(n.data).trim() === ''));
	if (!program || program.type !== 'Program' || ast.instance || stray || ast.module.end !== wrapped.length) {
		return parseFailure(file, 'the module did not parse as a single script');
	}
	// The prefix has no newline, so line numbers in `wrapped` are the file's.
	const ctx = newCtx(file, wrapped);
	walk(ctx, program, undefined, '');
	return finish(ctx, program.type);
}

/** Lint any file under src/ or static/ by extension. Code is walked; the
 * HTML shell, stylesheets, SVG and JSON get their own checks; ANY other type
 * is a failure, so a new kind of file cannot slip past unread. */
export function lintSource(file: string, source: string): LintReport {
	const path = normalisePath(file);
	if (path.endsWith('.svelte')) return lintSvelteReport(file, source);
	if (/\.(c|m)?(j|t)sx?$/.test(path)) return lintScriptReport(file, source);
	if (path.endsWith('.css')) return lintCssReport(file, source);
	if (/\.jsonl?$/.test(path)) return lintJsonReport(file, source);
	if (path.endsWith('.svg')) return lintSvgReport(file, source);
	if (path === 'src/app.html') return lintAppHtmlReport(file, source);
	const font = lintFontReport(file, path, source);
	if (font) return font;
	return parseFailure(file, 'unsupported file type: add a check for it before adding the file');
}

export function lintSvelte(file: string, source: string): Finding[] {
	return lintSvelteReport(file, source).findings;
}

export function lintScript(file: string, source: string): Finding[] {
	return lintScriptReport(file, source).findings;
}

/** The lint's own two files: they name every sink on purpose. */
const ALWAYS_EXEMPT = new Set(['src/lib/safety/lint-rules.ts', 'src/lib/safety/lint-rules.test.ts']);

export function isTestFile(path: string): boolean {
	return /\.test\.(c|m)?[jt]s$/.test(normalisePath(path));
}

/** `helpers.test` for `src/x/helpers.test.ts` and for `./helpers.test(.ts)`. */
function baseName(spec: string): string {
	const last = normalisePath(spec).split('/').pop() ?? '';
	return last.replace(/\.(c|m)?[jt]s$/, '');
}

/** Base names (`helpers.test`) of every module a NON-test file imports. */
export function importedBaseNames(reports: readonly Pick<LintReport, 'file' | 'imports'>[]): Set<string> {
	return new Set(reports.filter((r) => !isTestFile(r.file)).flatMap((r) => r.imports.map(baseName)));
}

/** Files the lint does not hold to its rules: its own two files, and test
 * files that no non-test file imports (so they never reach the shipped app).
 * Matching by base name over-approximates "imported": a name clash makes a
 * test file linted, never a shipped file exempt. */
export function isExempt(path: string, imported: ReadonlySet<string> = new Set()): boolean {
	const p = normalisePath(path);
	if (ALWAYS_EXEMPT.has(p)) return true;
	return isTestFile(p) && !imported.has(baseName(p));
}
