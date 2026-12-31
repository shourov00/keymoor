<div align="center">

<img src="docs/images/cover.png" alt="Keymoor: access, monitor and protect your servers, on macOS, Windows, Linux, Android, iPhone, iPad and the web">

# Keymoor

**Access. Monitor. Protect.**<br>
An SSH and SFTP client with a dashboard, a monitor and a security check for your servers.

<p>
  <a href="https://github.com/shourov00/keymoor/releases/latest"><img alt="Version 0.16.1" src="https://img.shields.io/badge/version-0.16.1%20beta-5442DB?style=flat-square"></a>
  <a href="LICENSE"><img alt="License: Apache 2.0" src="https://img.shields.io/badge/license-Apache--2.0-111214?style=flat-square"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platform-macOS%20|%20Windows%20|%20Linux%20|%20Android%20|%20iOS%20|%20web-555555?style=flat-square">
</p>

[Download](#download) ·
[What it does](#what-it-does) ·
[Install guide](docs/Install.md) ·
[Is it safe?](#is-it-safe) ·
[Build it](docs/Building.md) ·
[How it was built](https://fazleyrabbi.dev/projects/keymoor-ssh-sftp-client)

</div>

*A key gives you access. A mooring keeps you secure.* Keymoor puts both in one place: you work on your servers, and you see and fix what makes them unsafe.

Your hosts, keys and snippets live in an encrypted vault on your device. There is no subscription and no usage data, and on one device you need no account. If you want your devices to stay in step, sign in with Google: your vault is encrypted on the device first, so we cannot read it. You can also sync through a Firebase project of your own.

## Download

| System | File | Needs |
|---|---|---|
| <picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/platforms/apple-dark.svg"><img src="docs/images/platforms/apple.svg" height="20" align="absmiddle" alt=""></picture>&nbsp;&nbsp;**Mac** | [Keymoor-0.16.1.dmg](https://github.com/shourov00/keymoor/releases/latest/download/Keymoor-0.16.1.dmg) | macOS 26, Apple silicon or Intel |
| <img src="docs/images/platforms/windows.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Windows** | [Keymoor-0.16.1-Setup.exe](https://github.com/shourov00/keymoor/releases/latest/download/Keymoor-0.16.1-Setup.exe) | Windows 10 or 11, 64-bit |
| <picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/platforms/debian-dark.svg"><img src="docs/images/platforms/debian.svg" height="20" align="absmiddle" alt=""></picture>&nbsp;&nbsp;**Debian**<br><img src="docs/images/platforms/ubuntu.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Ubuntu**<br><img src="docs/images/platforms/mint.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Linux&nbsp;Mint**<br><img src="docs/images/platforms/kali.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Kali&nbsp;Linux**<br><img src="docs/images/platforms/raspberry-pi.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Raspberry&nbsp;Pi** | [amd64.deb](https://github.com/shourov00/keymoor/releases/latest/download/keymoor_0.16.1_amd64.deb) · [arm64.deb](https://github.com/shourov00/keymoor/releases/latest/download/keymoor_0.16.1_arm64.deb) | Debian 12, Ubuntu 22.04 or later |
| <img src="docs/images/platforms/fedora.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Fedora** | [x86_64.rpm](https://github.com/shourov00/keymoor/releases/latest/download/keymoor-0.16.1-1.x86_64.rpm) · [aarch64.rpm](https://github.com/shourov00/keymoor/releases/latest/download/keymoor-0.16.1-1.aarch64.rpm) | A current version |
| <img src="docs/images/platforms/arch.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Arch&nbsp;Linux**<br><img src="docs/images/platforms/opensuse.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**openSUSE**<br>**Any other Linux** | [x86_64.tar.gz](https://github.com/shourov00/keymoor/releases/latest/download/Keymoor-0.16.1-linux-x86_64.tar.gz) · [aarch64.tar.gz](https://github.com/shourov00/keymoor/releases/latest/download/Keymoor-0.16.1-linux-aarch64.tar.gz) | WebKitGTK 4.1 |
| <img src="docs/images/platforms/android.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Android** | [Keymoor-0.16.1.apk](https://github.com/shourov00/keymoor/releases/latest/download/Keymoor-0.16.1.apk) | Android 10 or later |
| <picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/platforms/apple-dark.svg"><img src="docs/images/platforms/apple.svg" height="20" align="absmiddle" alt=""></picture>&nbsp;&nbsp;**iPhone&nbsp;and&nbsp;iPad** | [Keymoor-0.16.1.ipa](https://github.com/shourov00/keymoor/releases/latest/download/Keymoor-0.16.1.ipa) | iOS or iPadOS 26, a free Apple ID and a computer |
| <img src="docs/images/platforms/browser.svg" height="20" align="absmiddle" alt="">&nbsp;&nbsp;**Browser** | [Run the hub](docs/Web-and-monitor.md) | A computer or server of yours |

On Linux it was tried on Debian 13 and Ubuntu 24.04. The others use the same kind of package; [tell us](https://github.com/shourov00/keymoor/issues) if one does not work.

Checksums are in [SHA256SUMS](https://github.com/shourov00/keymoor/releases/latest/download/SHA256SUMS).

### Installing

None of the files carries a paid signature, so most systems ask once whether you mean it.

- **Mac:** drag the app into Applications and open it. Press **Done**, then **System Settings > Privacy & Security > Open Anyway**.
- **Windows:** run the setup. On the blue screen press **More info**, then **Run anyway**. It needs no administrator.
- **Debian, Ubuntu:** `sudo apt install ./keymoor_0.16.1_amd64.deb`
- **Fedora:** `sudo dnf install ./keymoor-0.16.1-1.x86_64.rpm`
- **Any other Linux:** unpack the archive and run `sh install.sh` in it. It needs no root.
- **Android:** open the APK and allow your browser or file manager to install apps.
- **iPhone and iPad:** sign the file with your own Apple ID, with AltStore, SideStore or Sideloadly. The free ID has to renew it every 7 days.

From 0.16.0 on, the apps say when a new version is out and install it themselves on Mac, Windows, Linux and Android. Each download is checked against a list signed with the release key.

[The install guide](docs/Install.md) goes through every system step by step, with updating and removing.

## See it

<img src="docs/images/demo.gif" alt="Connecting to a server, running commands, then its dashboard, services and security page">

## What it does

[Terminal](#terminal) ·
[Session logs](#session-logs) ·
[Connections](#connections) ·
[Private access](#private-access) ·
[Files](#files) ·
[Dashboard](#dashboard) ·
[Server logs](#server-logs) ·
[Containers](#containers) ·
[Security of a server](#security-of-a-server) ·
[Wazuh](#wazuh) ·
[Monitor](#monitor) ·
[Hosts and keys](#hosts-and-keys) ·
[Import and export](#import-and-export) ·
[Sync](#sync) ·
[Protecting the app](#protecting-the-app) ·
[Updates](#updates) ·
[Make it yours](#make-it-yours)

### Terminal

<img src="docs/images/terminal.png" alt="Two terminals next to each other">

- Tabs that come back after a restart, up to 16 split panes, focus on one pane
- Typing in all panes at once
- Suggestions from your history, snippets, paths on the server and known commands
- Snippets with variables, run on one server or many, with tags and folders
- A command palette, and connecting right away with `user@host:port`
- Pasting a picture or file uploads it and types its path
- A message when a long command is done in the background
- Workspaces: a layout of panes saved under a name
- An assistant that writes commands and explains output, with your own Anthropic or OpenAI key (in the [apps](#what-each-version-has))

### Session logs

<img src="docs/images/logs.png" alt="The list of session logs, with date, device, host and bookmark">

What was on the screen of a terminal is saved by itself, encrypted like the rest of the vault.

- The last session of every host is kept, and every session you bookmark
- Search in everything that was on the screen, in names and in comments
- Sort by date, device, host or bookmark, and write a comment on a log
- Read a log in its own colours, play it again as it happened, copy it, or save it as text with or without the colours
- Leave out a single host, or switch logs off for good
- Logs reach your other devices only if you want them to sync
- A command history for each host: search it, copy a command, or make a snippet of it

### Connections

<img src="docs/images/forwarding.png" alt="Port forwarding rules: a database, an admin page, a site shown to the world, and a SOCKS proxy">

- Passwords, keys, certificates, 2FA questions, agent forwarding
- Post-quantum key exchange; old algorithms only for the hosts where you allow them
- Jump hosts, SOCKS5 and HTTP proxies, inherited from a group if you like
- Reconnecting by itself, and picking up tmux where it was
- Telnet, and in the [apps](#what-each-version-has) Mosh and local, remote and dynamic port forwarding
- Serial ports, and terminals on the computer itself (Mac, Windows, Linux)

### Private access

<img src="docs/images/machines.png" alt="Four machines reached through a server, three of them online, and a fifth that asks to be let in with a code">

Reach a computer at home from anywhere, without opening a port and without a VPN. The machine calls one of your servers, and the app reaches it through that one.

- A list of your machines that shows which are online
- Add one of your hosts, or paste a script on the machine and approve it with a code
- SSH stays encrypted from your device to the machine; the server cannot read it
- Nothing is downloaded: both sides use the OpenSSH that is there already

This is new. It was tested with Linux machines; the parts for a Mac or Windows machine have not been run yet. [How it works](docs/Private-access.md)

### Files

<img src="docs/images/files.png" alt="A server's files">

- Two panes, each this device or a server, and copying from server to server
- Whole folders, pause and resume, a question when a file exists already
- Editing in the app, with a warning if somebody else changed the file
- New, rename, delete, permissions, links, and files as root

### Dashboard

<img src="docs/images/dashboard.png" alt="Processor, memory, disk and network of a server, live">

Read over SSH from any Linux server. Nothing gets installed.

- Processor, memory, disks, network and processes, live; end a process that hangs
- Services and containers, with start, stop and restart, and [a tab of their own](#containers)
- Logins and failed attempts over a day, a week or a month, by address and by name

### Server logs

| The system journal, live | Web traffic |
|---|---|
| <img src="docs/images/server-logs.png" alt="The system journal of a server, with errors marked"> | <img src="docs/images/traffic.png" alt="Requests, visitors, errors and the most requested pages of a web server"> |

- The system journal, log files and the logs of containers, live
- Only warnings or errors, a filter as you type, or a search through the whole log
- Pause it, and save what you see
- Requests, visitors, errors, most requested and slowest pages from the logs of nginx, Apache and Caddy

### Containers

<img src="docs/images/container-logs.png" alt="The logs of three containers of a Compose project together, each in its own colour, with JSON and key=value lines split into fields">

Docker and Podman containers of a server, read over SSH like the rest of the dashboard.

- The containers grouped by Compose project, with their state and health check; star the ones you look at often
- What each one used of processor and memory over the last minutes, and its network and disk
- The log of one container live, or the logs of a whole project together, each container in its own colour
- Lines written as JSON or as `key=value` split into fields, nested ones with dots, such as `request.headers.Accept`
- Only errors or warnings, only standard or error output, a filter as you type, or a search through the whole log; wrap, copy or download what you see
- Start, stop and restart

<img src="docs/images/containers.png" alt="Five containers of a server with their state, health check, processor and memory over the last minute">

### Security of a server

<img src="docs/images/security.png" alt="What to change on a server, and who can get in">

One page says what is wrong with a server and what is fine:

| It looks at | And tells you about |
|---|---|
| The SSH server | Passwords accepted, the administrator logging in, accounts without a password |
| Users and keys | Who can get in, who has `sudo`, a second administrator, weak keys |
| The network | Whether a firewall is on, and databases and programs that everybody can reach |
| Guessed passwords | Whether fail2ban or a similar program locks out an address |
| Updates | Security updates that wait, whether they install themselves, a restart that is due |
| Containers | Those with all rights, and those that control Docker |
| Signs of an intruder | A library that is loaded into every program |

- Buttons fix what they can: **Allow keys only**, **Install fail2ban**, **Install updates by themselves**. Keys only is tried out first and taken back if the app cannot get in
- Block an address that guesses passwords, and let it in again
- Let the [monitor](#monitor) watch all of this around the clock

### Wazuh

<img src="docs/images/wazuh.png" alt="Connecting a server to Wazuh: address of the Wazuh server, password, agent name, version and dashboard">

[Wazuh](https://wazuh.com) is a free security platform that reads logs, watches files for changes and looks for known weaknesses on many servers. If you run a Wazuh server, on a machine of your own or in Docker, the app puts its agent on your servers and connects them. You choose:

| Setting | What for |
|---|---|
| Your Wazuh server | Its name or address as the server reaches it. Ports 1514 and 1515 must be open there |
| Password for new agents | Only if your Wazuh server asks for one. The app does not keep it |
| Name on the Wazuh server | How this server is called there |
| Agent version | The newest, or the one that fits an older Wazuh server. It stays at that version |
| Address of your Wazuh dashboard | For a button that opens it |

The Security page then shows whether the agent runs and whether your Wazuh server answers. You can point the agent at another Wazuh server or remove it again. Installing works on systems with apt, dnf or yum. **It has not been tried with a real Wazuh server yet.** What the agent finds is shown by Wazuh itself.

### Monitor

<img src="docs/images/monitor.png" alt="Websites, a port, a backup and a server, with the last checks and their uptime">

A small program on a server of yours keeps watching while your devices are off. The apps install it on a server for you, over SSH and with nothing open to the internet. The Windows, Linux and Android apps can also watch by themselves while they are open.

- **Websites** (status, words on the page, certificate), **ports**, **ping**, **DNS names**, **jobs that call in** such as backups, the **load and disks of a server**, and its **containers**: one that stops, keeps restarting or fails its health check
- How often to look, how long to wait, how many failures count, when to remind you, and who is told, for each monitor
- History, uptime over a year, a public status page, and quiet hours
- Messages by email, Telegram, Slack, Discord, ntfy, webhook or in the browser

<img src="docs/images/monitor-security.png" alt="What to look at on a watched server, and what changed on it">

It can watch the security of a server too, and tells you about

- a login from an address that was never used before, and a login after many wrong tries
- new users, new administrators and new SSH keys
- a port that is open now, a firewall or fail2ban that stopped
- changed SSH settings, passwords, `sudo` rights, scheduled jobs and other system files

### Hosts and keys

<img src="docs/images/hosts.png" alt="Hosts and groups with tags">

- Hosts in nested groups that pass on their settings; tags, favourites, logins used by many hosts
- Making keys, importing them, and installing one on a server; FIDO2 security keys such as YubiKeys (Mac, Windows, Linux)
- Hosts from AWS, DigitalOcean and Azure (in the [apps](#what-each-version-has))

### Import and export

<img src="docs/images/import.png" alt="Hosts found in the files of Tabby, WinSCP and FileZilla, before they are added">

Moving in takes a minute, and so does moving out. Choose files, a folder or a ZIP archive, and the app finds out what they are. Everything is read on your device.

- **From Termius, directly:** hosts, groups, logins with their passwords, keys, snippets, port forwardings and known hosts, read from Termius on the same computer (Mac, Windows, Linux)
- **From files of** Ansible, Ásbrú, Cyberduck, electerm, FileZilla, FinalShell, iTerm2, KiTTY, MobaXterm, mRemoteNG, Muon and Snowflake, OpenSSH, PuTTY, Remmina, Royal TS and TSX, SecureCRT, SuperPuTTY, Tabby, Termix, Windows Terminal, WindTerm, WinSCP and Xshell, from CSV tables and `known_hosts`
- **With the saved passwords** where the other app lets them be read, some after you enter its master password. Jump hosts, folders, port forwardings, proxies and notes come along
- **Export everything** as one archive, or for one program: OpenSSH with all key files, CSV, JSON, Ansible, electerm, FileZilla, iTerm2, PuTTY, Remmina, Royal TS, Tabby, Termix, WinSCP and `known_hosts`
- Passwords and private keys only leave if you say so, after a check that it is you

[What is read from which app](docs/Import-and-export.md)

### Sync

<img src="docs/images/sync.png" alt="Sync settings: what is synced, who can open the vault, and the devices">

Hosts, groups, keys, snippets, themes and settings on all your devices. Everything is encrypted before it leaves the device, so neither we nor Google can read it.

- In the downloads, sign in with Google and you are done. Or use a Firebase project of your own, on its free plan
- Decide whether passwords and private keys sync, and with your own project whether session logs do
- Let in a new device with a code from one you have, with the recovery key, or with a passphrase
- See every device, when it was last active and when it signed in; shut one out, and have its vault erased
- Stop at any time and keep everything here, or delete your account and all that was synced

[Setting it up](docs/Sync.md)

### Protecting the app

- Everything is encrypted on the device before it is stored or synced
- A password for the vault, locking after a time, and Touch ID or Face ID in the Apple apps
- A new host key is shown to you, and a changed one stops the connection
- A check for reused, weak and unused passwords and keys, Telnet, old algorithms and agent forwarding, and for passwords that leaked. Only five characters of a password's hash leave the device for that
- An encrypted backup file
- No account unless you sync, no usage data, no crash reports

### Updates

From 0.16.0 on, the apps say when a new version is out, and one button installs it and opens the app again.

- Mac: the new app takes the place of the old one; **Keymoor > Check for Updates…** looks at once
- Windows: the setup runs without questions
- Linux: the .deb or .rpm through the package manager, which asks for your password; the .tar.gz in place
- Android: the file goes to Android's installer
- iPhone and iPad: only a notice, because you sign the new file with your Apple ID
- Each download is checked against a list of the release's files, signed with the release key; anything else is thrown away

### Make it yours

- Light, dark or like the system, with a terminal theme for each
- Themes from iTerm2, Windows Terminal, Ghostty and kitty, or your own; a colour for each host, group or terminal
- Any font, size, cursor, contrast and number of lines
- Words highlighted by your own rules
- Your own shortcuts and touch keys in the Apple apps
- What copies, pastes, rings the bell and asks before closing

[Features](docs/Features.md) says how well each of these was tested, and what has not been tried yet.

## What each version has

| | Mac | iPhone, iPad | Windows, Linux, Android | Browser |
|---|:-:|:-:|:-:|:-:|
| SSH terminals, files, snippets, keys, logs | ✓ | ✓ | ✓ | ✓ |
| Dashboard, security, monitor, sync | ✓ | ✓ | ✓ | ✓ |
| Telnet, import from files, export | ✓ | ✓ | ✓ | ✓ |
| Machines behind your own server | ✓ | ✓ | ✓ | ✓ |
| Port forwarding, Mosh | ✓ | ✓ | ✓ | |
| Assistant, hosts from cloud accounts | ✓ | ✓ | ✓ | |
| Installing the monitor on a server | ✓ | ✓ | ✓ | |
| Local terminal, serial port, security keys | ✓ | | Windows, Linux | |
| Reading Termius directly | ✓ | | Windows, Linux | |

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
| [Private access](docs/Private-access.md) | Reaching machines at home through your own server |
| [Import and export](docs/Import-and-export.md) | What is read from which app, and every export format |
| [Sync](docs/Sync.md) | Signing in, your own Firebase project, or iCloud |
| [Privacy and security](docs/Privacy-and-security.md) | What is encrypted, what leaves your device |
| [Building](docs/Building.md) | Source layout, building, tests, releases |
| [Changelog](CHANGELOG.md) | What changed in each version |
| [Contributing](CONTRIBUTING.md) | How to report a problem or send a change |

## License

[Apache License 2.0](LICENSE). Copyright 2026 Fazley Rabbi. The licences of the software inside the app are in [Licenses.txt](apple/App/Resources/Licenses.txt).

Keymoor is made by [Fazley Rabbi](https://fazleyrabbi.dev), who wrote up [why and how it was built](https://fazleyrabbi.dev/projects/keymoor-ssh-sftp-client). Its name and icon are not covered by the license. Termius, Wazuh and other names belong to their owners; this project has no connection to them.
