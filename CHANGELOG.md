# Changelog

## 0.9.0 (25 December 2026)

The first public version, a beta. For Macs with macOS 26 or later, Apple silicon and Intel.

**To install:** open `Kodescape-Shell-0.9.0.dmg`, drag the app into Applications and open it. macOS stops it the first time because it has no paid Apple signature. Press Done, then Open Anyway under System Settings > Privacy & Security. [More in the install guide](docs/Install.md#mac).

What is in it:

- Terminals over SSH, Mosh, Telnet, serial and on this Mac, in tabs and split panes.
- SFTP in two panes with sortable columns, on a page of its own in the sidebar and by a folder button on every host.
- Port forwarding, jump hosts, proxies, snippets, session logs.
- A dashboard for Linux servers, with logs, web traffic, logins, services and a security page that fixes what it finds.
- A monitor that runs on a server of yours and writes to you when something goes down or changes.
- An encrypted vault, and sync through your own Firebase project.
- The same in the browser.

Known limits:

- The Mac app cannot sync through iCloud and has no widgets. Both need Apple's paid signature.
- iPad and iPhone were tried in the simulators only.
- Nobody outside the project has reviewed the encryption.
