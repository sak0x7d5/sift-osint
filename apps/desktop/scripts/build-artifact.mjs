// `npm run build:artifact`: the browser-hosted build (hash router, relative
// paths, output in build-artifact/). See the comment in vite.config.ts.
//
// Why a staged copy: the hash router refuses the `ssr` / `prerender` page
// options that src/routes/+layout.ts exports for the Tauri build, and Kit reads
// them from the file on disk. So the build runs in .artifact-stage/, a copy of
// the app with just those two lines removed. src/ is never modified, and the
// normal build never sees any of this.
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'svelte/compiler';

const root = fileURLToPath(new URL('..', import.meta.url));
const stage = join(root, '.artifact-stage');
const out = join(root, 'build-artifact');

function cleanStage() {
	if (!existsSync(stage)) return;
	// The node_modules junction must be removed as a link, never recursed into.
	try {
		unlinkSync(join(stage, 'node_modules'));
	} catch {
		/* not created yet */
	}
	rmSync(stage, { recursive: true, force: true });
}

// Stamp every HTML element in the staged .svelte files with the source file and
// line that wrote it, as data-src="src/…/File.svelte:42". A comment left on the
// published artifact then carries the exact place to edit, so a UI fix needs no
// search. Only the staged copy is rewritten; src/ and the Tauri build never see it.
function stampSources(dir) {
	let files = 0;
	let stamps = 0;
	for (const entry of readdirSync(dir, { recursive: true })) {
		const file = join(dir, entry);
		if (!file.endsWith('.svelte')) continue;
		const source = readFileSync(file, 'utf8');
		const ast = parse(source, { modern: true });
		const label = relative(stage, file).split(sep).join('/');
		const inserts = [];
		const walk = (node) => {
			if (!node || typeof node !== 'object') return;
			if (Array.isArray(node)) return node.forEach(walk);
			if (node.type === 'RegularElement' && typeof node.start === 'number') {
				const line = source.slice(0, node.start).split('\n').length;
				inserts.push([node.start + 1 + node.name.length, ` data-src="${label}:${line}"`]);
			}
			for (const [key, value] of Object.entries(node)) {
				if (key !== 'parent' && key !== 'metadata') walk(value);
			}
		};
		walk(ast.fragment);
		if (inserts.length === 0) continue;
		let out = source;
		for (const [at, text] of inserts.sort((a, b) => b[0] - a[0])) out = out.slice(0, at) + text + out.slice(at);
		writeFileSync(file, out);
		files += 1;
		stamps += inserts.length;
	}
	if (stamps === 0) throw new Error('no elements were stamped with their source location');
	console.log(`stamped ${stamps} elements in ${files} components with their source line`);
}

cleanStage();
mkdirSync(stage);
let status = 1;
try {
	for (const name of ['src', 'static', 'package.json', 'tsconfig.json', 'vite.config.ts']) {
		cpSync(join(root, name), join(stage, name), { recursive: true });
	}
	symlinkSync(join(root, 'node_modules'), join(stage, 'node_modules'), 'junction');

	const layout = join(stage, 'src', 'routes', '+layout.ts');
	const source = readFileSync(layout, 'utf8');
	const stripped = source.replace(/^export const (ssr|prerender) = (false|true);\r?\n/gm, '');
	if (stripped === source) throw new Error('no ssr/prerender export found in src/routes/+layout.ts to strip');
	writeFileSync(layout, stripped);

	stampSources(join(stage, 'src'));

	const vite = join(root, 'node_modules', 'vite', 'bin', 'vite.js');
	const run = spawnSync(process.execPath, [vite, 'build', '--mode', 'artifact'], { cwd: stage, stdio: 'inherit' });
	status = run.status ?? 1;
	if (status === 0) {
		// The fallback page is not rendered through Kit's relative-path rewriting, so
		// its asset references come out root-absolute. Make them relative to the page.
		const page = join(stage, 'build-artifact', 'index.html');
		const html = readFileSync(page, 'utf8')
			.replace(/(href|src)="\//g, '$1="./')
			.replace(/import\("\//g, 'import("./');
		const left = html.match(/.{0,40}(?:(?:href|src)="\/|import\("\/).{0,40}/g);
		if (left) throw new Error(`index.html still has root-absolute references: ${left.slice(0, 3).join(' | ')}`);
		writeFileSync(page, html);
		rmSync(out, { recursive: true, force: true });
		renameSync(join(stage, 'build-artifact'), out);
		console.log(`artifact build written to ${out}`);
	}
} catch (error) {
	console.error(`build-artifact: ${error instanceof Error ? error.message : error}`);
} finally {
	cleanStage();
}
process.exit(status);
