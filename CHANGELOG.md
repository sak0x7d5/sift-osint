# Changelog

What changed for people who use sift-osint, newest version first. The part
under a version becomes the text of its GitHub release.

One version number covers the desktop app and the command line.

## 0.3.0 (not released yet)

The first public release. It is a beta: it works, but expect rough edges, and
check what it tells you against the sources it names.

- **Desktop app for Windows.** Search a username, watch the scan site by site,
  and read one profile in which every fact names the page it came from.
- **Command line for Windows, Linux and macOS**, with the same results database.
- **AI on your own machine** by default, through llama.cpp. Hosted models are
  optional and off until you set one up.
- Sites that blocked the request or gave an unclear reply are listed as
  unresolved, never as "not found".
- Windows tells you when a scan ends while you are using another program.
- The AI no longer reads the names of a page's icons as part of its title.

### Good to know

- The installer is not signed yet, so Windows may warn that the publisher is
  unknown. `SHA256SUMS.txt` lets you check that your download is intact.
- In the desktop app, anchors need a local model. They do not work with a hosted
  one yet.
