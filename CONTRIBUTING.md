# Contributing

Bug reports, missed accounts and pull requests are all welcome.

## Reports

Use the [templates](https://github.com/sak0x7d5/sift-osint/issues/new/choose).
The most useful report is an account that exists and was missed: name the site,
and say whether the browser was used.

- **Use your own username or a made-up one.** Never post another person's
  profile, scan results or database.
- **Security problems** go through [SECURITY.md](.github/SECURITY.md), not a
  public issue.
- **Site rules** come from the WhatsMyName list, which is shipped unmodified.
  [NOTICE.md](NOTICE.md) explains why.

## Pull requests

For anything larger than a fix, open an issue first so we can agree on it before
you spend the time.

1. Branch from `main`. Name the branch after the change, such as
   `fix-empty-profile-export`.
2. Add a test that fails without your change.
3. Run the checks for the part you touched, listed below.
4. Write commit subjects as `type(scope): what changed`, for example
   `fix(scan): keep partial results when a scan is cancelled`.
5. If people who use sift-osint will notice the change, add a line to the top
   section of [CHANGELOG.md](CHANGELOG.md).

A pull request can be merged when **Ready to merge** is green. It runs only the
checks your files need. macOS is checked after the merge and before a release.

`main` should always be good enough to release. Keep unfinished work on its
branch, or off by default behind a setting.

## Setting up

You need Python 3.13 with [Poetry](https://python-poetry.org) and tox, a stable
[Rust](https://rustup.rs) toolchain, and Node 22 for the desktop app.

| Part | Where | Checks |
| - | - | - |
| Command line | `sift_osint/`, `tests/` | `tox` runs the lint and the tests. While working: `poetry install --with dev`, then `poetry run pytest -m "not online and not validate_targets"` |
| Rust crates | `crates/` ([overview](crates/README.md)) | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` |
| Desktop app | `apps/desktop/` ([overview](apps/desktop/README.md)) | `npm ci`, `npm run check`, `npm run lint`, `npm test`; the window itself with `npm run tauri dev` |

The desktop app's own Rust tests (`cargo test` in `apps/desktop/src-tauri`) are
written for Windows.

Tests must not use real people's pages or reach live sites. Point `SIFT_DB` and
`SIFT_CONFIG` at scratch files when you try a change, so that your own results
stay out of it.

A new Rust or npm library must have a licence that allows it to be shipped.
`devel/third_party_licenses.py` holds the list of accepted ones and stops the
installer build on any other.

## Releases

Only the maintainer publishes a release.

1. `python devel/version.py set X.Y.Z`, and finish the changelog section.
2. Merge that, then push a tag `vX.Y.Z-rc.1` and try the pre-release it makes.
3. Push the tag `vX.Y.Z`. Every check runs again on that commit, and the
   installer, the Python package and their checksums are published if all pass.
4. Save a small database written by that version, with made-up usernames only,
   as `tests/golden/released/X.Y.Z.sqlite`. Later versions are tested against it.

By contributing you agree that your work is released under the
[MIT licence](LICENSE).
