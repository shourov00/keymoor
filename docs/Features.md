# Features

| Mark | Meaning |
|---|---|
| ● | Automated tests, mostly against real programs such as OpenSSH, Mosh, tmux, bash, zsh and fish |
| ◐ | Partly tested, or tested with stand-ins for an outside service |
| ○ | Written, but nobody has seen it work yet |

The Mac app and the web version are in daily use. **The others are new, and nobody has used them on a real device yet:**

| App | Tried so far |
|---|---|
| iPhone, iPad | In the simulators |
| Android | In the emulator with Android 16: terminal, keyboard, files, copying both ways, background, dark mode |
| Linux | On Ubuntu 24.04 and Debian 13: installing, starting, updating, removing. The Fedora package has only been built |
| Windows | With Wine: setup, starting without its window, updating, removing. **Its window has not been seen on a real Windows yet** |

## Connections

| Feature | | Remarks |
|---|---|---|
| SSH with password, key, certificate, questions (2FA) | ● | |
| Post-quantum key exchange, ML-DSA keys, compression | ● | |
| Old algorithms for network gear | ● | Off until you switch them on for a host |
| Host key check, changed keys, known hosts | ● | |
| Jump hosts, also inherited from a group; SOCKS5 and HTTP proxies | ● | |
| Agent forwarding, the system's SSH agent | ● | System agent on the Mac only |
| Mosh, Telnet | ● | |
| Serial console | ◐ | Mac, Windows, Linux; tested with a virtual port on the Mac |
| Local terminal | ● | Mac, Windows, Linux |
| Local, remote and dynamic port forwarding, saved rules | ● | iPadOS pauses it in the background |
| Automatic reconnect, resuming tmux | ● | |
| Hosts found in the local network | ○ | |

## Private access

[How it works](Private-access.md)

| Feature | | Remarks |
|---|---|---|
| Linux machines through a Linux server: adding, approving, reaching, coming back after a lost network or a restart, removing | ● | With two Debian machines in Docker, nobody uses it daily yet |
| The page Machines | ● | In the browser; the Mac, iPhone and iPad have a page of their own, looked at with made-up machines on the iPhone |
| Mac and Windows machines | ○ | |

## Terminal

| Feature | | Remarks |
|---|---|---|
| Tabs that come back after a restart, split panes up to 16, typing in all panes, focus mode, workspaces | ● | |
| Command palette, quick connect with `user@host:port` | ● | |
| Suggestions from history, snippets, paths and known commands | ● | bash, zsh and fish |
| Snippets with variables, run on many hosts | ● | |
| Session logs: encrypted, with search, bookmarks, comments, playback, export | ● | Can be turned off |
| Pasting a file or picture uploads it and types its path | ● | |
| Themes, also imported from iTerm2, Windows Terminal, Ghostty and kitty; fonts; own shortcuts | ● | |
| Highlighting of words with your own rules | ● | |
| Commands from a description, explaining output | ◐ | With your own Anthropic or OpenAI key |
| Sharing a terminal | ◐ | Needs your own [account server](../core/crates/server/README.md) |

## Files (SFTP)

| Feature | | Remarks |
|---|---|---|
| Two panes, each this device or a server; upload, download, server to server, whole folders | ● | |
| Pause, resume, retry, conflicts | ● | A broken copy goes on where it stopped |
| New, rename, delete, permissions, links, files as root | ● | |
| Editing in the app | ● | Warns when somebody else changed the file |
| Editing in another app, uploading on every save | ○ | Mac only |
| Drag and drop, preview | ○ | |
| Servers in the Files app and the Finder | ○ | Needs a paid Apple signature |

## Dashboard

Linux servers, over SSH. Nothing gets installed.

| Feature | | Remarks |
|---|---|---|
| Processor, memory, disks, network and processes, live | ● | |
| System journal, log files, containers' logs: live, search, filter | ● | |
| Web traffic from access logs | ● | nginx, Apache, Caddy |
| Logins and failed attempts | ● | |
| Services and containers, starting and stopping them | ◐ | |
| Containers tab: use of each container, logs of one or of a whole Compose project together, JSON and `key=value` lines split into fields | ◐ | The reading of Docker and of lines is tested; the web screens were tried against a stand-in for Docker, the Apple ones only built |

## Security of a server

| Feature | | Remarks |
|---|---|---|
| SSH settings, users, keys, firewall, fail2ban, waiting updates, open ports, containers | ● | |
| Fixes: keys only, fail2ban, automatic security updates | ● | Tried with apt; dnf, yum, zypper, apk and pacman are written, not tried |
| Blocking an address and letting it in again | ● | Tried with iptables; ufw and firewalld are written, not tried |
| Wazuh agent: installing, pointing elsewhere, removing | ◐ | Never connected to a real Wazuh server yet |

## Monitor

| Feature | | Remarks |
|---|---|---|
| Websites, ports, DNS names, jobs that call in, load of a server | ● | |
| Ping | ◐ | The system has to allow it to ordinary users |
| Warning before a certificate ends | ○ | |
| Security of a server around the clock | ● | |
| History, uptime over a year, public status page | ● | |
| Email, Telegram, Slack, Discord, ntfy, webhook | ◐ | Tested with stand-ins |
| Messages in the browser | ◐ | |
| Installing the hub from the app | ● | From every app, on Linux with systemd |
| Hubs on several servers, next to each other | ◐ | In every app. The browser shows the hub it comes from. Tested with stand-ins |

## Vault and sync

| Feature | | Remarks |
|---|---|---|
| Nested groups with inherited settings, tags, identities | ● | |
| Making and importing keys, installing a key on a server | ● | |
| Keys in the Secure Enclave | ○ | |
| FIDO2 security keys | ◐ | USB on Mac, Windows and Linux; no real key was tried |
| Import from `~/.ssh`, CSV and the files of more than 20 programs, also with their passwords | ◐ | Tested with files made after the formats, not with files from every program itself |
| Export in 14 formats, on request with passwords and keys | ● | Every format is read back in the tests |
| Import from Termius on Mac, Windows and Linux | ◐ | Reads its local data after you allow it. Tried with a real Termius on the Mac only. An update of Termius may break it |
| Hosts from AWS, DigitalOcean and Azure | ◐ | |
| Encrypted backup file, app lock | ● | |
| Check for reused, weak, unused and leaked passwords and keys | ● | |
| Sync by signing in with Google, list of devices, signing out from afar | ● | In the downloads from 0.12.0 |
| Sync through your own Firebase project | ● | |
| Sync through iCloud | ○ | Needs a paid Apple membership and your own build |
| Shared vaults | ◐ | Needs your own account server |

## Windows, Linux, Android and web

These four share their screens. They have terminals, files, snippets, keys, logs, dashboard, security, monitor, sync, Telnet, import and export. The three apps add port forwarding, Mosh, the assistant, hosts from cloud accounts and installing the monitor. Windows and Linux also have local terminals, serial ports, security keys and the import from Termius. A web page in a browser may not do these things.

| Feature | | Remarks |
|---|---|---|
| The hub inside the app, reachable from this device only | ● | |
| Google sign-in through your own browser, handed back to the app | ◐ | Tested with a stand-in for Google |
| Files and pages open in the system's own programs, downloads in its Downloads folder | ◐ | |
| Android: typing with corrections and suggestions of the keyboard | ● | |
| Android: connections go on in the background, with a notification | ◐ | |
| Files connect again by themselves after a sleep | ● | |
| Updates itself: Windows silently, Linux through its package or in place, Android through its installer, Mac in place; iPhone and iPad only hear of it | ○ | The check of the signed list is tested; installing has not been tried on any system yet |

## Not there

Languages other than English, FTP, font ligatures, voice input of its own.
