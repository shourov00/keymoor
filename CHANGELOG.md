# Changelog

## 0.16.1 (31 December 2026)

**On a Mac, the pointer is an arrow over what covers a terminal.** Over the search bar or a question on top of a terminal, it showed the text cursor or the hand of a link from the terminal underneath. **The command palette marks the row under the pointer**, on Mac, iPhone and iPad, so you see what a click runs. Nothing else changed: the Windows, Linux and Android files are the same as 0.16.0 with the new number. Apps from 0.16.0 offer this version as an update, so this is the first update that installs from inside the app.

## 0.16.0 (31 December 2026)

**The app updates itself.** When a new version is out, a line at the bottom of the window says so. On a Mac, **Update and Restart** puts the new version in place of the old one and opens it; on Windows the setup runs without questions and opens the app again; on Linux the .deb or .rpm asks for your password, the .tar.gz needs none; on Android, **Update** hands the file to Android's installer. Every download is checked against a list signed with the key of Keymoor's releases, so a changed file is thrown away. The iPhone and iPad app says when a new version is out, but has to be signed again with your Apple ID, as before. Versions up to 0.15.0 cannot do this, so this version is the last one to install by hand. [Install guide](docs/Install.md).

## 0.15.0 (31 December 2026)

**The monitor watches containers.** Switch on **A container stops or is unhealthy** for a server, and you hear when one of its Docker or Podman containers that ran stops, keeps restarting or fails its health check. The server's page on the Monitor tab lists its containers and their state. The hub has to be updated, and the script put on the server again. [How it works](docs/Web-and-monitor.md#what-it-can-watch).

**A Containers tab on the dashboard.** Its sidebar lists the server's Docker or Podman containers by Compose project, with a dot for their state and a mark for their health check; star the ones you look at often. The overview shows how much processor and memory each one used over the last minutes. Pick a container to follow its log live, with its network, disk, processor and memory above it, or pick a project to read the logs of all its containers together, each in its own colour. Lines written as JSON or as `key=value` are split into fields, nested ones with dots, such as `request.headers.Accept`. Filter by level and by standard or error output, search the whole log, wrap long lines, copy or download what is shown.

Both work in every app: Mac, Windows, Linux, Android, iPhone, iPad and the browser.

Still a beta.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Keymoor-0.15.0.dmg` |
| Windows 10 and 11, 64-bit | `Keymoor-0.15.0-Setup.exe` |
| Debian, Ubuntu, Mint | `keymoor_0.15.0_amd64.deb`, or `arm64` |
| Fedora | `keymoor-0.15.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Keymoor-0.15.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Keymoor-0.15.0.apk` |
| iPhone and iPad, version 26 or later | `Keymoor-0.15.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

**To update from 0.14.0 or 0.13.0:** install the new file over the old one. Your vault and the hub you use now stay. On a Mac, macOS may ask whether the new version may use the key in your Keychain: choose **Always Allow**.

Known limits:

- The Containers tab was tried in the browser against a test server with a stand-in for Docker. On Mac, iPhone and iPad it was built but not looked at, so [tell us](https://github.com/shourov00/keymoor/issues) if something is wrong. Podman was not tried.
- Watching containers was tested with automatic tests on a throwaway Linux server.
- Every hub has its own monitors and its own ways to tell people. A hub cannot report that its own server is down.
- Signing in with a real Google account was tried on a Mac only. On the other systems it was tested with a stand-in for Google.
- Everybody shares one free Firebase allowance. If it is used up, syncing pauses until the next day, and the app goes on working on each device.
- Session logs do not sync through the shared project.
- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window. The Fedora package has only been built.
- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Nobody outside the project has reviewed the encryption.

## 0.14.0 (29 December 2026)

**Monitoring several servers now works in every app.** Version 0.13.0 brought it to Mac, iPhone and iPad only. Now Windows, Linux and Android have it too: put a monitor on each server with **Add server…** on the Monitor page, and switch between them at the top. A dot shows how each one is doing, and the mark in the sidebar counts what is down on all of them. [How it works](docs/Web-and-monitor.md#from-the-app-without-a-name).

Fixed on Windows, Linux and Android:

- **Disconnect this device** did nothing for a long time if the server did not answer. It now works at once.
- If the server was already down when the app started, there was no way to reach **Disconnect this device**. Now there is.
- **Remove from the server** showed nothing while it worked. It now shows its progress, and says why if it fails.

The Mac, iPhone and iPad apps have no changes except the version number. In the browser nothing new is shown: a page there comes from one hub, and shows that one.

Still a beta, for Mac, Windows, Linux, Android, iPhone, iPad and the browser.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Keymoor-0.14.0.dmg` |
| Windows 10 and 11, 64-bit | `Keymoor-0.14.0-Setup.exe` |
| Debian, Ubuntu, Mint | `keymoor_0.14.0_amd64.deb`, or `arm64` |
| Fedora | `keymoor-0.14.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Keymoor-0.14.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Keymoor-0.14.0.apk` |
| iPhone and iPad, version 26 or later | `Keymoor-0.14.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

**To update from 0.13.0 or 0.12.0:** install the new file over the old one. Your vault and the hub you use now stay. On a Mac, macOS may ask whether the new version may use the key in your Keychain: choose **Always Allow**.

Known limits:

- On Windows, Linux and Android, several servers were tested with automatic tests in a browser that stands in for the app, with two throwaway Linux servers. They were not tried in the finished apps, so [tell us](https://github.com/shourov00/keymoor/issues) if something is wrong.
- Every hub has its own monitors and its own ways to tell people. A hub cannot report that its own server is down.
- Signing in with a real Google account was tried on a Mac only. On the other systems it was tested with a stand-in for Google.
- Everybody shares one free Firebase allowance. If it is used up, syncing pauses until the next day, and the app goes on working on each device.
- Session logs do not sync through the shared project.
- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window. The Fedora package has only been built.
- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Nobody outside the project has reviewed the encryption.

## 0.13.0 (29 December 2026)

New on Mac, iPhone and iPad: **monitor several servers**. Until now the app could show one hub, and a hub only measures the server it runs on. Now you can put one on each server with **Add Server…** on the Monitor page, and switch between them at the top. A dot shows how each one is doing. [How it works](docs/Web-and-monitor.md#from-the-app-without-a-name).

Fixed on Mac, iPhone and iPad:

- **Disconnect This Device** did nothing for a long time if the server did not answer. It now works at once.
- **Remove from the Server** showed nothing while it worked. It now shows its progress, and says why if it fails.
- An old error stayed on the Monitor page after disconnecting, and errors were shown as program code.

The Windows, Linux, Android and web versions have no changes except the version number. They still show one hub.

Still a beta, for Mac, Windows, Linux, Android, iPhone, iPad and the browser.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Keymoor-0.13.0.dmg` |
| Windows 10 and 11, 64-bit | `Keymoor-0.13.0-Setup.exe` |
| Debian, Ubuntu, Mint | `keymoor_0.13.0_amd64.deb`, or `arm64` |
| Fedora | `keymoor-0.13.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Keymoor-0.13.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Keymoor-0.13.0.apk` |
| iPhone and iPad, version 26 or later | `Keymoor-0.13.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

**To update from 0.12.0:** install the new file over the old one. Your vault and the hub you use now stay. On a Mac, macOS may ask whether the new version may use the key in your Keychain: choose **Always Allow**.

Known limits:

- Several hubs were tested with automatic tests only, so [tell us](https://github.com/shourov00/keymoor/issues) if something is wrong.
- Every hub has its own monitors and its own ways to tell people. A hub cannot report that its own server is down.
- Signing in with a real Google account was tried on a Mac only. On the other systems it was tested with a stand-in for Google.
- Everybody shares one free Firebase allowance. If it is used up, syncing pauses until the next day, and the app goes on working on each device.
- Session logs do not sync through the shared project.
- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window. The Fedora package has only been built.
- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Nobody outside the project has reviewed the encryption.

## 0.12.0 (27 December 2026)

New: **sync by signing in with Google**. The downloads no longer need a Firebase project of your own: sign in on each device, and your hosts, keys and snippets are there. Everything is encrypted on the device first, so we cannot read it. A project of your own still works, and stays in use if you have set one up. [How it works, and what we can see](docs/Sync.md).

- **Delete My Account** deletes your vault, the list of devices and the account.
- Syncing reads much less from Firebase after many entries changed at once.

Still a beta, for Mac, Windows, Linux, Android, iPhone, iPad and the browser.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Keymoor-0.12.0.dmg` |
| Windows 10 and 11, 64-bit | `Keymoor-0.12.0-Setup.exe` |
| Debian, Ubuntu, Mint | `keymoor_0.12.0_amd64.deb`, or `arm64` |
| Fedora | `keymoor-0.12.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Keymoor-0.12.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Keymoor-0.12.0.apk` |
| iPhone and iPad, version 26 or later | `Keymoor-0.12.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

**To update from 0.11.0:** install the new file over the old one. Your vault stays. On a Mac, macOS may ask whether the new version may use the key in your Keychain: choose **Always Allow**.

Known limits:

- Signing in with a real Google account was tried on a Mac only. On the other systems it was tested with a stand-in for Google, so [tell us](https://github.com/shourov00/keymoor/issues) if it does not work.
- Everybody shares one free Firebase allowance. If it is used up, syncing pauses until the next day, and the app goes on working on each device.
- Session logs do not sync through the shared project.
- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window. The Fedora package has only been built.
- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Nobody outside the project has reviewed the encryption.

## 0.11.0 (25 December 2026)

New: **private access**. Reach a machine at home through a server of your own, without opening a port and without a VPN. The new page Machines lists them and shows which are online. You need a Linux server that both can reach. [How it works](docs/Private-access.md).

Still a beta, for Mac, Windows, Linux, Android, iPhone, iPad and the browser.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Keymoor-0.11.0.dmg` |
| Windows 10 and 11, 64-bit | `Keymoor-0.11.0-Setup.exe` |
| Debian, Ubuntu, Mint | `keymoor_0.11.0_amd64.deb`, or `arm64` |
| Fedora | `keymoor-0.11.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Keymoor-0.11.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Keymoor-0.11.0.apk` |
| iPhone and iPad, version 26 or later | `Keymoor-0.11.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

**To update from 0.10.0:** install the new file over the old one. Your vault stays. On a Mac, macOS may ask whether the new version may use the key in your Keychain: choose **Always Allow**.

Known limits:

- Private access was tested with Linux machines. The scripts that add a Mac or a Windows machine have not been run yet, so [tell us](https://github.com/shourov00/keymoor/issues) if one does not work.
- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window. The Fedora package has only been built.
- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Nobody outside the project has reviewed the encryption.

## 0.10.0 (25 December 2026)

Kodescape Shell is now **Keymoor**, with a new icon. It can do the same as version 0.9.0 and is still a beta, for Mac, Windows, Linux, Android, iPhone, iPad and the browser.

Fixed: importing a text file with a line of only `=` could end the import with a crash.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Keymoor-0.10.0.dmg` |
| Windows 10 and 11, 64-bit | `Keymoor-0.10.0-Setup.exe` |
| Debian, Ubuntu, Mint | `keymoor_0.10.0_amd64.deb`, or `arm64` |
| Fedora | `keymoor-0.10.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Keymoor-0.10.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Keymoor-0.10.0.apk` |
| iPhone and iPad, version 26 or later | `Keymoor-0.10.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

**If you have Kodescape Shell 0.9.0:** Keymoor is an app of its own beside it and starts empty. In the old app choose Export, Kodescape Shell (JSON), with passwords and keys. Import that file into Keymoor, delete the file, then remove the old app. If you sync, it is enough to set up sync in Keymoor.

Known limits:

- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window. The Fedora package has only been built.
- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Nobody outside the project has reviewed the encryption.

## 0.9.0 (25 December 2026)

The first public version, a beta, for Mac, Windows, Linux, Android, iPhone, iPad and the browser.

| System | File |
|---|---|
| Mac, macOS 26 or later | `Kodescape-Shell-0.9.0.dmg` |
| Windows 10 and 11, 64-bit | `Kodescape-Shell-0.9.0-Setup.exe` |
| Debian, Ubuntu, Mint | `kodescape-shell_0.9.0_amd64.deb`, or `arm64` |
| Fedora | `kodescape-shell-0.9.0-1.x86_64.rpm`, or `aarch64` |
| Any other Linux | `Kodescape-Shell-0.9.0-linux-x86_64.tar.gz`, or `aarch64` |
| Android 10 or later | `Kodescape-Shell-0.9.0.apk` |
| iPhone and iPad, version 26 or later | `Kodescape-Shell-0.9.0.ipa`, which you sign with your own Apple ID |

**To install:** none of the files has a paid signature, so most systems warn once. [The install guide](docs/Install.md) says what to press.

What is in it:

- Terminals over SSH, Mosh, Telnet, serial and on this computer, in tabs and split panes.
- SFTP in two panes with sortable columns, on a page of its own in the sidebar and by a folder button on every host.
- Port forwarding, jump hosts, proxies, snippets, session logs.
- Import from Termius and more than 20 other programs, and export in 14 formats.
- A dashboard for Linux servers, with logs, web traffic, logins, services and a security page that fixes what it finds.
- A monitor that runs on a server of yours and writes to you when something goes down or changes.
- An encrypted vault, and sync through your own Firebase project.
- The same screens in the browser and in the Windows, Linux and Android apps, from a small phone to a 4K screen. Text has the size that is usual on each system and follows the text size set in the browser or on the phone.

Known limits:

- The Mac, iPhone and iPad files cannot sync through iCloud and have no widgets. Both need Apple's paid signature.
- Android has no local terminals, serial ports or security keys, and cannot read Termius directly.
- In the browser there is no port forwarding, Mosh or assistant.
- A Linux desktop without a keyring asks for the vault's password at every start.
- iPhone, iPad and Android were tried in simulators only. The Windows app was tried with Wine only, without seeing its window.
- Nobody outside the project has reviewed the encryption.
