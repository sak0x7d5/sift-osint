# Data and privacy

- [Where your data lives](#where-your-data-lives)
- [Deleting data](#deleting-data)
- [What is sent where](#what-is-sent-where)
- [Responsible use](#responsible-use)

## Where your data lives

Nothing is written to the folder you run from.

| | Windows | Linux | macOS |
| - | - | - | - |
| Database | `%LOCALAPPDATA%\sift-osint\sift-osint.db` | `~/.local/share/sift-osint/sift-osint.db` | `~/Library/Application Support/sift-osint/sift-osint.db` |
| Settings | `%LOCALAPPDATA%\sift-osint\config.toml` | `~/.config/sift-osint/config.toml` | `~/Library/Application Support/sift-osint/config.toml` |

The database holds the pages that were fetched, the facts read from them and the
finished profiles, by username. It stays until you delete it. It is not encrypted.

From version 0.3.0 on, sift-osint refuses to open a database that a newer version has
written, so that it cannot damage it. Install the newer version to use it.

Set `SIFT_DB` and `SIFT_CONFIG` to use other files. Pointing `SIFT_DB` at a
temporary file gives you a database to throw away, which is the right choice for
demos, tests and anything you do not want to keep.

### Coming from `sherlock-rm`

You do not need to move anything. The first time the desktop app starts, it copies
the old `sherlock.db` and `config.toml` into the new folder and leaves the originals
untouched. The command line keeps reading the old files until a new one exists.

After the copy, the old files are no longer read, and you can delete the `sherlock`
folder when you like. The old `SHERLOCK_DB` and `SHERLOCK_CONFIG` variables still
work when the new ones are not set.

## Deleting data

Deleting a username removes its results, stored pages, extracted facts and profile.
You are shown what will go and asked first. The deleted text is overwritten in the
database file, so it cannot be read back out of it.

- **Desktop app:** select the username in the **Library** and press **Delete**.
- **Terminal interface** (`sift-osint ui`): select it on the RESULTS tab and press
  `delete`, or use **Delete this username**.
- **Command line:** there is no command for this yet. Use one of the two above, or
  delete the database file to remove everything.

Versions before 0.3.0 left the text of deleted usernames in the free space of the
file. Version 0.3.0 clears that out once, the first time it opens the database. If
that is not possible, for example because the disk is full, it tries again the next
time.

An old `sherlock.db` from `sherlock-rm` is a separate file and is never changed, so it
can still hold a username you deleted. Delete that file if you no longer need it.

## What is sent where

| Sent to | When | What |
| - | - | - |
| The sites being checked | every scan | a request for the username's page |
| Your model server | when AI is on | page text, to the address you set up; by default your own machine |
| A hosted model provider | only if you choose one | the text of every profile page found |
| `cloakbrowser.dev`, or GitHub as a fallback | once, to download the browser | a download request |
| `api.github.com` | once per command line scan; in the desktop app only when you ask, or at startup if you turn that on | a check for a newer release; if it fails, nothing else is affected |

The terminal interface can also check for a new release when it opens. That is off
until you turn on **Update → check on startup**, and nothing is downloaded until you
press Update.

The desktop app has the same two choices in **Settings**: a **Check for updates**
button, and a check at startup that is off by default and runs at most every six
hours. It only tells you about a new version and opens the download page. It does not
download or install anything itself.

A proxy set with `--proxy`, or in the settings, is used for requests to the sites. The
desktop app also uses it for the update check. If you set none, plain HTTPS requests
and that check go through the proxy of your system, if it has one.

[NOTICE.md](../NOTICE.md#services-still-consumed-from-upstream) lists every address
with the file that uses it.

## Responsible use

sift-osint collects publicly visible information about people and assembles it into
a profile. That is a different act from checking whether a username is taken, and
it carries obligations.

- **Have a reason.** Authorised security assessments, looking into your own accounts
  and exposure, or research with an ethics framework behind it. Not stalking,
  harassment, doxxing, or building files on people who have not consented.
- **Public does not mean unrestricted.** Collecting scattered public facts into one
  profile can be regulated even when every fact is public. Depending on where you
  and the person are, the GDPR or a similar law may apply, including duties you
  cannot meet after the fact.
- **You are responsible for the data.** The database on your disk holds personal
  data about real people. Where it is kept, who can read it, how long you keep it
  and deleting it when you are done are up to you.
- **Scraping may break a site's terms of service**, whether or not the data is
  public. That is between you and the site.
- **A hosted model is another recipient.** The pages you collect are then processed
  by that provider as well as by you. If your reason for collecting them does not
  cover sharing them, use a local model.
- **Do not republish captured pages.** They are working data, not something to
  commit to a repository or attach to a report.

The authors provide this software under the MIT licence, without warranty, and are
not responsible for how you use it.
