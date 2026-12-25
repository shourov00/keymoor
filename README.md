<div align="center">

<img src="docs/images/cover.png" alt="Kodescape Shell: SSH, files and the health of your servers, on macOS, Windows, Linux, Android, iPhone, iPad and the web">

# Kodescape Shell

**An SSH and SFTP client with a dashboard, a monitor and a security check for your servers.**

<p>
  <a href="https://github.com/shourov00/kodescape-shell/releases/latest"><img alt="Version 0.9.0" src="https://img.shields.io/badge/version-0.9.0%20beta-5442DB?style=flat-square"></a>
  <a href="LICENSE"><img alt="License: Apache 2.0" src="https://img.shields.io/badge/license-Apache--2.0-111214?style=flat-square"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platform-macOS%20|%20Windows%20|%20Linux%20|%20Android%20|%20iOS%20|%20web-555555?style=flat-square">
</p>

[Download](#download) ·
[What it does](#what-it-does) ·
[Install guide](docs/Install.md) ·
[Is it safe?](#is-it-safe) ·
[Build it](docs/Building.md)

</div>

Your hosts, keys and snippets live in an encrypted vault on your device. There is no account, no subscription and no usage data. If you want your devices to stay in step, they sync through a Firebase project of your own, and everything in it is encrypted first.

## Download

| System | File | Needs |
|---|---|---|
| **Mac** | [Kodescape-Shell-0.9.0.dmg](https://github.com/shourov00/kodescape-shell/releases/latest/download/Kodescape-Shell-0.9.0.dmg) | macOS 26, Apple silicon or Intel |
| **Windows** | [Kodescape-Shell-0.9.0-Setup.exe](https://github.com/shourov00/kodescape-shell/releases/latest/download/Kodescape-Shell-0.9.0-Setup.exe) | Windows 10 or 11, 64-bit |
| **Debian, Ubuntu, Mint** | [amd64.deb](https://github.com/shourov00/kodescape-shell/releases/latest/download/kodescape-shell_0.9.0_amd64.deb) · [arm64.deb](https://github.com/shourov00/kodescape-shell/releases/latest/download/kodescape-shell_0.9.0_arm64.deb) | Debian 12, Ubuntu 22.04 or later |
| **Fedora** | [x86_64.rpm](https://github.com/shourov00/kodescape-shell/releases/latest/download/kodescape-shell-0.9.0-1.x86_64.rpm) · [aarch64.rpm](https://github.com/shourov00/kodescape-shell/releases/latest/download/kodescape-shell-0.9.0-1.aarch64.rpm) | A current version |
| **Any other Linux** | [x86_64.tar.gz](https://github.com/shourov00/kodescape-shell/releases/latest/download/Kodescape-Shell-0.9.0-linux-x86_64.tar.gz) · [aarch64.tar.gz](https://github.com/shourov00/kodescape-shell/releases/latest/download/Kodescape-Shell-0.9.0-linux-aarch64.tar.gz) | WebKitGTK 4.1 |
| **Android** | [Kodescape-Shell-0.9.0.apk](https://github.com/shourov00/kodescape-shell/releases/latest/download/Kodescape-Shell-0.9.0.apk) | Android 10 or later |
| **iPhone and iPad** | [Kodescape-Shell-0.9.0.ipa](https://github.com/shourov00/kodescape-shell/releases/latest/download/Kodescape-Shell-0.9.0.ipa) | iOS or iPadOS 26, a free Apple ID and a computer |
| **Browser** | [Run the hub](docs/Web-and-monitor.md) | A computer or server of yours |

Checksums are in [SHA256SUMS](https://github.com/shourov00/kodescape-shell/releases/latest/download/SHA256SUMS).

### Installing

None of the files carries a paid signature, so most systems ask once whether you mean it.

- **Mac:** drag the app into Applications and open it. Press **Done**, then **System Settings > Privacy & Security > Open Anyway**.
- **Windows:** run the setup. On the blue screen press **More info**, then **Run anyway**. It needs no administrator.
- **Debian, Ubuntu:** `sudo apt install ./kodescape-shell_0.9.0_amd64.deb`
- **Fedora:** `sudo dnf install ./kodescape-shell-0.9.0-1.x86_64.rpm`
- **Any other Linux:** unpack the archive and run `sh install.sh` in it. It needs no root.
- **Android:** open the APK and allow your browser or file manager to install apps.
- **iPhone and iPad:** sign the file with your own Apple ID, with AltStore, SideStore or Sideloadly. The free ID has to renew it every 7 days.

[The install guide](docs/Install.md) goes through every system step by step, with updating and removing.

## See it

<img src="docs/images/demo.gif" alt="Connecting to a server, running commands, then its dashboard, services and security page">

| Dashboard | Security of a server |
|---|---|
| <img src="docs/images/dashboard.png" alt="Processor, memory, disk and network of a server, live"> | <img src="docs/images/security.png" alt="What to change on a server, and who can get in"> |
| **Files** | **Terminal in split panes** |
| <img src="docs/images/files.png" alt="A server's files"> | <img src="docs/images/terminal.png" alt="Two terminals next to each other"> |

## What it does

### Terminal

- Tabs that come back after a restart, up to 16 split panes, focus on one pane
- Typing in all panes at once
- Suggestions from your history, snippets, paths on the server and known commands
- Snippets with variables, run on one server or many
- Session logs, encrypted, with search, bookmarks, comments, playback and export
- Themes, also from iTerm2, Windows Terminal, Ghostty and kitty; your own fonts, shortcuts and highlighted words
- Pasting a picture or file uploads it and types its path
- In the [Apple apps](#what-each-version-has): saved workspaces, and an assistant that writes commands and explains output, with your own Anthropic or OpenAI key

### Connections

- Passwords, keys, certificates, 2FA questions, agent forwarding
- Post-quantum key exchange; old algorithms only for the hosts where you allow them
- Jump hosts, SOCKS5 and HTTP proxies, inherited from a group if you like
- Host keys checked, changed ones stopped
- Reconnecting by itself, and picking up tmux where it was
- In the [Apple apps](#what-each-version-has): Mosh, Telnet, and local, remote and dynamic port forwarding. On the Mac also serial ports and local terminals

### Files

- Two panes, each this device or a server, and copying from server to server
- Whole folders, pause and resume, a question when a file exists already
- Editing in the app, with a warning if somebody else changed the file
- New, rename, delete, permissions, links, and files as root

### Dashboard

Read over SSH from any Linux server. Nothing gets installed.

- Processor, memory, disks, network and processes, live
- System journal, log files and containers' logs, live, with search and filters
- Web traffic from the logs of nginx, Apache and Caddy
- Logins and failed attempts
- Services and containers, with start, stop and restart

### Security of a server

- SSH settings, users and their keys, firewall, fail2ban, waiting updates, open ports and containers on one page
- Buttons that fix what it finds: keys only, fail2ban, automatic security updates
- Blocking an address that guesses passwords, and letting it in again
- Putting the [Wazuh](https://wazuh.com) agent on a server, if you run Wazuh

### Monitor

A small program on a server of yours keeps watching while your devices are off. The Apple apps install it on a server for you. The Windows, Linux and Android apps have it inside and watch while they are open.

- Websites, ports, ping, DNS names, certificates, jobs that call in, load and disks of a server
- Security around the clock: logins from new addresses, changed users, keys, ports and system files
- History, uptime over a year and a public status page
- Messages by email, Telegram, Slack, Discord, ntfy, webhook or in the browser

### Vault and sync

- Hosts in nested groups that pass on their settings, tags, identities
- Making keys, importing them, and installing one on a server; FIDO2 security keys on the Mac
- Import from `~/.ssh`, PuTTY, MobaXterm, SecureCRT and CSV, and on the Mac from Termius
- Hosts from AWS, DigitalOcean and Azure in the Apple apps
- App lock, recovery key, encrypted backup file
- A check for reused, weak, unused and leaked passwords and keys
- Sync through your own Firebase project with Google sign-in, on the free plan
- A list of your devices, and signing one out from afar

[Features](docs/Features.md) says how well each of these was tested, and what has not been tried yet.

## What each version has

| | Mac | iPhone, iPad | Windows, Linux, Android | Browser |
|---|:-:|:-:|:-:|:-:|
| SSH terminals, files, snippets, keys, logs | ✓ | ✓ | ✓ | ✓ |
| Dashboard, security, monitor, sync | ✓ | ✓ | ✓ | ✓ |
| Port forwarding, Mosh, Telnet | ✓ | ✓ | | |
| Assistant, workspaces, hosts from cloud accounts | ✓ | ✓ | | |
| Installing the monitor on a server | ✓ | ✓ | | |
| Local terminal, serial port, security keys | ✓ | | | |
| Import from Termius | ✓ | | | |

The Mac, iPhone and iPad apps are written in SwiftUI. The Windows, Linux and Android apps show the web version in a window of their own and bring everything it needs with them.

## Is it safe?

- The vault is encrypted on the device before anything is stored or synced.
- In the Windows, Linux, Android and web versions, SSH runs inside the page. The hub between it and the server passes on encrypted bytes and cannot read them.
- Unknown and changed host keys are never accepted silently.
- **Nobody outside the project has reviewed the encryption yet.** This is a beta: keep a second way into your servers.

[How your data is protected](docs/Privacy-and-security.md). Found a hole? [Report it privately](SECURITY.md).

## Documentation

| | |
|---|---|
| [Install](docs/Install.md) | Every system, updating, removing |
| [Features](docs/Features.md) | Everything it can do and how far it was tested |
| [Web version and monitor](docs/Web-and-monitor.md) | Running the hub, on your computer or a server |
| [Sync](docs/Sync.md) | Your own Firebase project or iCloud |
| [Privacy and security](docs/Privacy-and-security.md) | What is encrypted, what leaves your device |
| [Building](docs/Building.md) | Source layout, building, tests, releases |
| [Changelog](CHANGELOG.md) | What changed in each version |
| [Contributing](CONTRIBUTING.md) | How to report a problem or send a change |

## License

[Apache License 2.0](LICENSE). Copyright 2026 Fazley Rabbi. The licences of the software inside the app are in [Licenses.txt](apple/App/Resources/Licenses.txt).

"Kodescape Shell" and its icon are not covered by the license. Termius, Wazuh and other names belong to their owners; this project has no connection to them.
