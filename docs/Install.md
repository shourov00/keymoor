# Install

[Mac](#mac) · [Windows](#windows) · [Linux](#linux) · [Android](#android) · [iPhone and iPad](#iphone-and-ipad) · [Web](#web)

Take the files only from [Releases](https://github.com/shourov00/keymoor/releases/latest). None of them has a paid signature, so most systems warn once. If you would rather not trust a download, [build it yourself](Building.md).

`SHA256SUMS`, next to the files, holds their checksums:

| System | In the folder with the file and `SHA256SUMS` |
|---|---|
| Mac | `shasum -a 256 --ignore-missing -c SHA256SUMS` |
| Linux | `sha256sum --ignore-missing -c SHA256SUMS` |
| Windows (PowerShell) | `Get-FileHash .\Keymoor-0.16.0-Setup.exe`, then compare with the line in `SHA256SUMS` |

## Mac

You need macOS 26 or later, on Apple silicon or Intel.

1. Get `Keymoor-0.16.0.dmg`.
2. Open it and drag **Keymoor** into **Applications**.
3. Open the app. macOS says that it cannot check it. Press **Done**.
4. Open **System Settings > Privacy & Security**, scroll down to Security, press **Open Anyway** and confirm with your password.

You do this once per version. From then on the app opens normally.

### Why macOS warns

Apple only vouches for apps whose makers pay for its developer program. This app is not signed that way, so macOS cannot tell who made it. Your own build opens without a warning.

### Without the clicks

If the checksum is right, you can skip steps 3 and 4 by removing the mark that macOS puts on downloads:

```sh
xattr -dr com.apple.quarantine "/Applications/Keymoor.app"
```

### Updating

From 0.16.0 on, a line at the bottom of the window says when a new version is out. **Update and Restart** downloads it, checks it, puts it in place of the old one and opens it; **Keymoor > Check for Updates…** looks at once. If the app is in a folder your account cannot change, it opens the new disk image instead, and you drag the app over the old one. Older versions: download the new one and replace the app in Applications. Your vault stays either way. macOS may ask whether the new version may use the key in your Keychain: enter your Mac's password and choose **Always Allow**. It asks because every unsigned version looks like a different app to it.

### What this edition does not have

iCloud sync, Sign in with Apple, widgets, servers in the Finder, and keys and secrets that travel through iCloud Keychain. All of them need Apple's paid signature. Sync works [by signing in with Google](Sync.md).

### Removing

Make a backup first if you want to keep your hosts: Settings, Sync and Backup. Then delete the app, the folder `~/Library/Application Support/Keymoor`, and the entries `com.kodescape.keymoor` in Keychain Access.

## Windows

You need Windows 10 or 11, 64-bit.

1. Get `Keymoor-0.16.0-Setup.exe` and open it.
2. Windows shows a blue screen, "Windows protected your PC", because the file has no paid signature. Press **More info**, then **Run anyway**.
3. Go through the setup. It installs for you alone and needs no administrator.

The app shows its window with Microsoft Edge WebView2. Windows 11 has it, and so do most computers with Windows 10. If it is missing, the setup offers to open Microsoft's page, where it is free.

**Updating:** from 0.16.0 on, the app says when a new version is out. **Update and restart** installs it without questions and opens it again. Before that, run the newer setup. Your vault stays.

**Removing:** Settings, Apps, Installed apps, Keymoor. Your vault stays in `%LOCALAPPDATA%\Keymoor`; delete that folder if you do not need it any more.

## Linux

The app needs WebKitGTK 4.1, which the packages bring with them: Debian 12, Ubuntu 22.04, Fedora, or anything newer.

**Debian, Ubuntu, Mint** (`arm64` instead of `amd64` on ARM)

```sh
sudo apt install ./keymoor_0.16.0_amd64.deb
```

**Fedora** (`aarch64` instead of `x86_64` on ARM)

```sh
sudo dnf install ./keymoor-0.16.0-1.x86_64.rpm
```

**Any other**, without root:

```sh
tar xf Keymoor-0.16.0-linux-x86_64.tar.gz
cd Keymoor-0.16.0-linux-x86_64 && sh install.sh
```

It goes into `~/.local` and tells you if WebKitGTK is missing. On Arch the package is `webkit2gtk-4.1`.

**Without a password for the vault**, or to stay unlocked for a while, the app needs the keyring of your desktop. GNOME, KDE and most others have one. Without any, install `gnome-keyring`, or type the vault's password at every start.

**Updating:** from 0.16.0 on, the app says when a new version is out. With the .deb or .rpm, **Update and restart** asks for your password, because the system installs it; with the .tar.gz it needs none. Before that, install the newer file the same way. Your vault stays.

**Removing:** `sudo apt remove keymoor`, `sudo dnf remove keymoor`, or `sh install.sh --remove`. Your vault stays in `~/.local/share/keymoor`; delete that folder if you do not need it any more.

## Android

You need Android 10 or later.

1. Get `Keymoor-0.16.0.apk` on the device and open it.
2. Android asks whether your browser or file manager may install apps. Allow it, go back and press **Install**. Play Protect may ask once more.
3. While a terminal is open or a file is copied, the app shows a notification. It keeps Android from ending your connections in the background.

Downloads from a server go to the Downloads folder.

**Updating:** from 0.16.0 on, the app says when a new version is out, and **Update** hands it to Android. The first time, Android asks you to let Keymoor install apps; after that it only asks you to confirm, and on Android 12 or later not even that. Before that, open the newer APK. Your vault stays.

**Removing:** like any app. This deletes the vault on the device, so make a backup first if you do not sync: Settings, Back up.

## iPhone and iPad

You need version 26 of iOS or iPadOS. Apple allows no apps from outside its store unless you sign them yourself, with your own Apple ID. The free one is enough, but then you have to renew the app every 7 days. There are two ways.

### With a sideloading tool

This works from a Mac or a Windows computer, without Xcode.

1. Set up one of these tools as its page says: [AltStore](https://altstore.io), [SideStore](https://sidestore.io) or [Sideloadly](https://sideloadly.io). They are not ours. They ask for your Apple ID, because Apple signs the app for you; use a second Apple ID if you prefer.
2. Get `Keymoor-0.16.0.ipa` and open it with the tool.
3. On the device, trust your Apple ID under Settings, General, VPN & Device Management, and switch on Developer Mode under Settings, Privacy & Security. Then open the app.

AltStore and SideStore renew the app by themselves when they can. Your data stays as long as you do not delete the app.

**Updating:** from 0.16.0 on, the app says when a new version is out. It cannot install it itself, because the file has to be signed again with your Apple ID: open the new .ipa with the same tool.

This edition has no iCloud sync, no Sign in with Apple, no widgets and no servers in the Files app. Sync works [by signing in with Google](Sync.md).

### With Xcode

You need a Mac with Xcode 26.

1. [Build the core](Building.md#the-app) once.
2. Create `apple/Config/Local.xcconfig` with a name of your own. Git ignores this file.

   ```
   APP_BUNDLE_ID = com.yourname.shell
   DEVELOPMENT_TEAM = ABCDE12345
   ```

   Your team appears in Xcode under Settings, Accounts, after you sign in with your Apple ID.
3. Run `cd apple && xcodegen && open App.xcodeproj`.
4. Connect the device with a cable and switch on its Developer Mode under Settings, Privacy & Security.
5. Choose the scheme **App (free Apple ID)** and your device, and press Run.
6. The first time, the device asks you to trust your Apple ID under Settings, General, VPN & Device Management.

With a free Apple ID the app stops opening after 7 days. Press Run again to renew it. Your data stays as long as you do not delete the app.

## Web

See [Web version and monitor](Web-and-monitor.md).
