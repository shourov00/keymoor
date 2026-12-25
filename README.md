<div align="center">

<img src="docs/images/icon.png" width="96" alt="">

# Kodescape Shell

**An SSH and SFTP client for Mac, iPad, iPhone and the web, with a dashboard, a monitor and a security check for your servers.**

<p>
  <a href="https://github.com/shourov00/kodescape-shell/releases/latest"><img alt="Version 0.9.0" src="https://img.shields.io/badge/version-0.9.0%20beta-5442DB?style=flat-square"></a>
  <a href="LICENSE"><img alt="License: Apache 2.0" src="https://img.shields.io/badge/license-Apache--2.0-111214?style=flat-square"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platform-macOS%2026%20|%20iOS%2026%20|%20web-555555?style=flat-square">
</p>

**[Download for Mac](https://github.com/shourov00/kodescape-shell/releases/latest)** ·
[Install guide](docs/Install.md) ·
[Features](docs/Features.md) ·
[Run the web version](docs/Web-and-monitor.md) ·
[Build it](docs/Building.md)

<img src="docs/images/hero.png" alt="Kodescape Shell on a Mac, an iPad and an iPhone">

</div>

Your hosts, keys and snippets live in an encrypted vault on your device. There is no account, no subscription and no usage data. If you want your devices to stay in step, they sync through a Firebase project of your own, and everything in it is encrypted first.

## See it

<img src="docs/images/demo.gif" alt="Connecting to a server, running commands, then its dashboard, services and security page">

| Dashboard | Security of a server |
|---|---|
| <img src="docs/images/dashboard.png" alt="Processor, memory, disk and network of a server, live"> | <img src="docs/images/security.png" alt="What to change on a server, and who can get in"> |
| **Files** | **Terminal in split panes** |
| <img src="docs/images/files.png" alt="A server's files"> | <img src="docs/images/terminal.png" alt="Two terminals next to each other"> |

## What it does

- **Terminal.** Tabs, up to 16 split panes, typing in all panes at once, themes, suggestions from your history, session logs you can play back.
- **Connections.** Keys, passwords, certificates and 2FA, jump hosts, proxies, Mosh, Telnet, serial, and local, remote and dynamic port forwarding.
- **Files.** Two panes, copying between servers, pause and resume, editing in place, permissions, files as root.
- **Dashboard.** Load, memory, disks, network, processes, logs, web traffic, logins and services, read over SSH. Nothing gets installed.
- **Security.** How a server is locked, who can get in, and buttons that fix it: keys only, fail2ban, automatic security updates, blocking an address. Connects to [Wazuh](https://wazuh.com) if you run it.
- **Monitor.** A small program on a server of yours checks websites, ports and servers around the clock and writes to you by email, Telegram, Slack, Discord, ntfy or webhook.
- **Vault.** Encrypted on the device, with recovery key, app lock and import from `~/.ssh`, PuTTY, MobaXterm, SecureCRT, CSV and Termius.

[Features](docs/Features.md) lists all of it, and says what has not been tried yet.

## Install

### Mac

1. Download `Kodescape-Shell-0.9.0.dmg` from [Releases](https://github.com/shourov00/kodescape-shell/releases/latest). It needs macOS 26 or later.
2. Open it and drag the app into Applications.
3. The app has no paid Apple signature, so macOS stops it the first time. Open it once, press **Done**, then go to **System Settings > Privacy & Security** and press **Open Anyway**.

[The install guide](docs/Install.md) shows how to check the download, a one-line alternative to step 3, updating and removing.

### iPad and iPhone

Apple allows no downloads outside its store, so you build the app yourself. A free Apple ID is enough: [iPad and iPhone](docs/Install.md#ipad-and-iphone).

### Web

```sh
git clone https://github.com/shourov00/kodescape-shell.git && cd kodescape-shell
cd web && npm ci && npm run core && npm run build && cd ..
cd core && cargo build --release -p hub && cd ..
core/target/release/hub
```

The hub prints an address with a key. Open it in your browser. [More about the web version](docs/Web-and-monitor.md).

## Is it safe?

- The vault is encrypted on the device before anything is stored or synced.
- In the web version, SSH runs inside your browser. The hub between you and the server passes on encrypted bytes and cannot read them.
- Unknown and changed host keys are never accepted silently.
- **Nobody outside the project has reviewed the encryption yet.** This is a beta: keep a second way into your servers.

[How your data is protected](docs/Privacy-and-security.md). Found a hole? [Report it privately](SECURITY.md).

## Documentation

| | |
|---|---|
| [Install](docs/Install.md) | Mac download, iPad and iPhone, updating, removing |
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
