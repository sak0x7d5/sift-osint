// `npm run lint`: the safety lint (src/lib/safety/lint-rules.ts) over EVERY
// file under src/ and static/. Node >= 22.18 runs the .ts rule module
// directly (type stripping).
//
// Nothing is skipped by extension: code (.svelte/.ts/.js/...) is parsed and
// walked; the HTML shell, stylesheets, SVG and JSON get their own checks; any
// other file type is a failure. A file whose AST root was not entered fails
// the run too -- "no problems" must mean every file was read.
//
// Exempt: the lint's own two files, and test files that no non-test file
// imports (decided from the parsed import declarations, not from names).
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { importedBaseNames, isExempt, lintSource } from '../src/lib/safety/lint-rules.ts';

const root = fileURLToPath(new URL('..', import.meta.url));

function* files(dir) {
	for (const name of readdirSync(dir)) {
		const path = join(dir, name);
		if (statSync(path).isDirectory()) yield* files(path);
		else yield path;
	}
}

const reports = [];
for (const base of ['src', 'static']) {
	for (const path of files(join(root, base))) {
		const rel = relative(root, path);
		reports.push(lintSource(rel, readFileSync(path, 'utf8')));
	}
}

const imported = importedBaseNames(reports);
const findings = [];
const counts = { code: 0, html: 0, inert: 0, exempt: 0 };
for (const report of reports) {
	if (isExempt(report.file, imported)) {
		counts.exempt++;
		continue;
	}
	findings.push(...report.findings);
	if (report.root !== null && report.nodes > 0) counts[report.kind]++;
	else if (report.findings.length === 0) {
		findings.push({ file: report.file, line: 0, rule: 'not-walked', message: 'the file was not walked' });
	}
}

const summary =
	`${counts.code} code files parsed and walked, ${counts.html} HTML shell checked, ` +
	`${counts.inert} inert files (css/json/fonts) checked, ${counts.exempt} exempt (the lint itself, unimported tests)`;
for (const f of findings) console.error(`${f.file}:${f.line}  ${f.rule}  ${f.message}`);
if (findings.length > 0) {
	console.error(`\nsafety lint: ${findings.length} problem(s); ${summary}`);
	process.exit(1);
}
console.log(`safety lint: ${summary}; no problems`);
