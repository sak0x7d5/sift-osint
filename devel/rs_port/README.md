# Rust port, Phase 0 baseline

Frozen outputs of the current Python code. The Rust port has to reproduce them.
Everything is synthetic (invented users, example.com URLs). Nothing comes from a
real database or a real scan.

## make_golden.py

Writes `tests/golden/`. No network, no clock, no randomness.

    python devel/rs_port/make_golden.py            # rewrite tests/golden
    python devel/rs_port/make_golden.py --out DIR  # write somewhere else

Run it twice and diff the two outputs: they are identical, including
`sample.sqlite`, on the machine that wrote them.

What it writes:

- `hashes.json` and `pass_one/`, `synthesis_hash_inputs/`: the Pass 1 contract
  hash and the exact bytes behind it (prompt, compact schema, contract), the
  schemas as sent in `response_format`, the full request body, and four Pass 2
  input-hash cases with the inputs stored so Rust can replay them. The schema
  files keep pydantic's key order on purpose.
- `sample.sqlite`, `sample.schema.sql`, `sample.rows.json`: a database built
  through `SiftDB`. Timestamps are rewritten to fixed values afterwards.
- `show/`: stdout of the real `sift-osint show` for each synthetic user (JSON,
  default, `--profile`, `--sources`, `--unresolved`), 100 columns, no colour.
- `settings/`: config files and the resolved settings for four flag combos.
- `detection/`, `manifest.adapted.json`, `manifest.rejected.json`,
  `regexes.json`: detection verdict table, the adapted WMN manifest, per-site
  fingerprints, and every regex shipped (all in the legacy `data.json`).
- `paths.json`: where the database and config resolve. The Windows block is
  real and only reproducible on Windows; the Linux and macOS blocks are
  simulated (see `provenance` inside the file).

`tests/test_golden_baseline.py` regenerates everything into a temp folder and
compares. If you change a contract on purpose, rerun the generator and commit
the new files with the change.

`tests/golden/` uses `* -text` so git never rewrites line endings. Text goldens
avoid the `.txt` extension because `.gitignore` ignores `*.txt`.

## capture_chromium_flags.py

Launches `PlaywrightEngine` as a scan does, opens `about:blank`, and records the
Chromium command line, binary path and versions. Not run by tests.

    python devel/rs_port/capture_chromium_flags.py --out PATH.json

Uses `psutil` if installed, else PowerShell `Get-CimInstance` on Windows. The
output holds machine paths and a random `--fingerprint` seed, so keep it out of
the repository.
