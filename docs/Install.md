# Install

## Mac

You need macOS 26 or later, on Apple silicon or Intel.

1. Get `Kodescape-Shell-0.9.0.dmg` from [Releases](https://github.com/shourov00/kodescape-shell/releases/latest). Take it only from there.
2. Open it and drag **Kodescape Shell** into **Applications**.
3. Open the app. macOS says that it cannot check it. Press **Done**.
4. Open **System Settings > Privacy & Security**, scroll down to Security, press **Open Anyway** and confirm with your password.

You do this once per version. From then on the app opens normally.

### Why macOS warns

Apple only vouches for apps whose makers pay for its developer program. This app is not signed that way, so macOS cannot tell who made it. If you would rather not trust a download, [build it yourself](Building.md): your own build opens without a warning.

### Check the download

`SHA256SUMS` is next to the download. In the folder with both files:

```sh
shasum -a 256 -c SHA256SUMS
```

It must answer `OK`. After that you can also skip steps 3 and 4 by removing the mark that macOS puts on downloads:

```sh
xattr -dr com.apple.quarantine "/Applications/Kodescape Shell.app"
```

### Updating

Download the new version and replace the app in Applications. Your vault stays. macOS may ask whether the new version may use the key in your Keychain: enter your Mac's password and choose **Always Allow**. It asks because every unsigned version looks like a different app to it.

### What this edition does not have

iCloud sync, Sign in with Apple, widgets, servers in the Finder, and keys and secrets that travel through iCloud Keychain. All of them need Apple's paid signature. Sync works [through Firebase](Sync.md).

### Removing

Make a backup first if you want to keep your hosts: Settings, Sync and Backup. Then delete the app, the folder `~/Library/Application Support/Kodescape Shell`, and the entries `com.kodescape.shell` in Keychain Access.

## iPad and iPhone

You need a Mac with Xcode 26, an iPad or iPhone with version 26 or later, and an Apple ID. The free one is enough.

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
