# The desktop app's settings, explained

The app keeps its text short. This page has the detail behind it.

## What leaves your PC

- A scan sends a request to each site it checks, from your PC or through your
  proxy. With no proxy in Settings, the app uses the one Windows or the
  environment names, if there is one.
- With a model on your PC, page text and profiles stay on your PC.
- With a cloud provider, the text of every page a scan finds is sent to that
  company. The usernames you search are often in it. The app asks you to agree
  first, and you can withdraw that in Settings.
- If you turn on "Check for updates on startup", the app asks GitHub for a new
  version when it opens, at most every six hours.

A line at the top of the window appears when a cloud model, a proxy or fast mode
is on. No line means none of them is.

## Scanning

| Fetching | What it does |
| - | - |
| Auto | Uses plain requests, and the stealth browser only for sites that need it. |
| Browser | Opens every site in the stealth browser. The most accurate, and the slowest. |
| Fast mode | Never uses the browser. It does not wait for sites that build their page with scripts, like Instagram, so a real account can show as not found. Its results are marked "fast check". |

**Calibration** finds out which sites need the browser, by checking each site both
ways. A site is stale when that was more than 14 days ago or its rule has changed.
Each site is saved as it finishes, so you can stop at any time.

**The stealth browser** is CloakBrowser, from CloakHQ, under its own license. The
download is checked against its signature before it is installed. The command line
version of sift-osint uses the same copy, so removing it removes it for both.

## AI model

The AI reads the pages a scan found and builds the profile. Scans work without it.

**On this PC** needs two free downloads:

- `llama-server`, from [llama.cpp](https://github.com/ggml-org/llama.cpp/releases).
  sift looks for it by itself, then starts and stops it for you.
- A model file (`.gguf`). See [Which model](../README.md#which-model). Put it in a
  folder and choose that folder.

**A cloud provider** needs an account with that company and an API key: a private
code, like a password, that you create on their website. The app keeps it in the
Windows credential store, not in the settings file. A cloud model cannot yet check
accounts against what you know.

Under **Advanced**:

- *Server address*: where the model answers. Change it only if you run your own
  `llama-server` on another port, or your service gave you its own address.
- *Temperature*: how much the answers may vary. 0.1 keeps facts steady.

## Files

Results are in one database file and settings in another. Settings, Data & updates
shows where they are. See also
[Where your data lives](../README.md#where-your-data-lives).
