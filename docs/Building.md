# Building

| Folder | What it is |
|---|---|
| `core/` | Rust: connections, files, forwarding, encryption, database, merging. `core/crates/hub` is the program behind the web version and the monitor, `core/crates/server` the optional account server |
| `web/` | The web version. Encryption and SSH run in the browser, as WebAssembly |
| `desktop/` | The Windows and Linux app: a window around the web version, with the hub inside |
| `android/` | The Android app, made the same way, built without Gradle |
| `apple/App`, `apple/Widgets`, `apple/Files` | The screens of the Mac, iPad and iPhone app, and everything that talks to Apple's systems |
| `apple/Packages/AppLogic` | How the app behaves, without screens, so it can be tested alone |
| `design/` | Colours and sizes of all versions. `node design/build.mjs` writes them into the web version and the app |
| `services/firebase` | The Firestore rules: `firestore.rules` lets only one account in, `everyone.rules` gives everybody a place of their own |
| `scripts/` | Building, testing and releasing |

## The app

You need Xcode 26 or later, [Rust](https://rustup.rs) with `rustup`, and XcodeGen (`brew install xcodegen`).

```sh
scripts/build-core.sh          # about 10 minutes the first time
scripts/build-hub.sh           # optional, needs Docker: lets the app install the monitor on a server
cd apple && xcodegen && open App.xcodeproj
```

| Scheme | For |
|---|---|
| `App` | Mac App Store, TestFlight, iPad and iPhone with a paid membership |
| `App (outside the App Store)` | Mac, signed with a Developer ID |
| `App (free Apple ID)` | Your own devices, without a paid membership |
| `App (download)` | The Mac, iPhone and iPad files on the releases page, without a developer's signature |

Names and IDs are in `apple/Config/Product.xcconfig`. Your own go into `apple/Config/Local.xcconfig`, which git ignores:

```
APP_BUNDLE_ID = com.yourname.shell
DEVELOPMENT_TEAM = ABCDE12345
FIREBASE_PROJECT = your-project
FIREBASE_KEY = the apiKey of your firebaseConfig
GOOGLE_CLIENT_ID = 123-abc.apps.googleusercontent.com
GOOGLE_URL_SCHEME = com.googleusercontent.apps.123-abc
```

Only the first two are needed. `scripts/build-app.sh mac` (or `ipad`, `direct`) compiles without signing.

## Windows and Linux

You need Docker, and `cd web && npm ci && npm run core` once. Everything else is inside the containers, so this works on any system:

```sh
scripts/release-windows.sh             # the setup for Windows, 64-bit
scripts/release-linux.sh arm64 amd64   # .deb, .rpm and .tar.gz for each
```

The icons of all apps come from `web/public/icon.svg`: change it, then run `node scripts/icons.mjs` in `web/`.

While working on it, `cd desktop && KEYMOOR_WEB=../web/dist cargo run` starts the app with the page that `npm run build` made in `web/`.

## Android

You need the Android SDK with platform 36, build tools and NDK, a JDK, and the Rust targets `aarch64-linux-android`, `armv7-linux-androideabi` and `x86_64-linux-android`.

```sh
scripts/release-android.sh             # or: quick, for one kind of processor
```

Android only updates an app that is signed with the same key as before. Without `ANDROID_KEYSTORE` and `ANDROID_KEYSTORE_PASSWORD` the script signs with a test key that it makes in `build/android`. For a release of your own, make a key with `keytool`, keep it outside the repository and back it up.

## The web version

See [Web version and monitor](Web-and-monitor.md). To build in your Firebase project, copy `web/.env.example` to `web/.env.local`. While working on it, run the hub and `cd web && npm run dev`.

## Tests

```sh
cd core && cargo test --workspace      # needs the programs listed in .github/workflows/core.yml
(cd core && cargo build -p hub && cargo build -p hub --features here --example app) && (cd web && npm run core && npm test)
scripts/build-core.sh linux && swift test --package-path apple/Packages/AppLogic      # on Linux
scripts/build-app.sh ipad && scripts/build-app.sh mac && scripts/test-app.sh          # walks through the app
scripts/test-hub.sh                    # needs Docker: installs the hub on a server that is thrown away
scripts/test-link.sh                   # needs Docker: private access between two machines that are thrown away
scripts/test-guard.sh                  # needs Docker: looks at how that server is locked, and locks it better
```

On a Mac, a few tests fail because they need Linux or a newer `bash` than the Mac's own.

The workflows in `.github` do not run by themselves. Start them by hand under Actions.

## Your Firebase project in the apps

The source holds nobody's project, so an app that you build asks for one. To build yours in:

| You want | Do this |
|---|---|
| Your own Mac, iPad or iPhone app | Fill in `apple/Config/Local.xcconfig`, as shown under [The app](#the-app) |
| Your own web version | Copy `web/.env.example` to `web/.env.local` |
| Downloads for many people, on every system | Copy `.env.example` to `.env`; the `scripts/release-*.sh` read it |

Git ignores all three files. For downloads that many people sign in to:

1. In the [Firebase console](https://console.firebase.google.com/), create a project and a Firestore database in production mode. Under Authentication, switch on Google and add `localhost` to the authorized domains: the Windows, Linux and Android apps sign in from there.
2. Under Firestore, Rules, publish `services/firebase/everyone.rules`. Without these rules, others either cannot sync at all or could reach the data of everybody. `cargo test -p core-ffi --test firebase` tries these rules with several accounts.
3. In the project settings, add a web app and an Apple app with the bundle ID `com.kodescape.keymoor`, or your own.
4. Copy the values into `.env` and run the release scripts. They say which project they build in.

The project ID, `apiKey` and client ID can be read out of every app, as in any app that uses Firebase. They only say which project is meant; the rules and the encryption protect the data. Never put a service account, a password or any other private key into an app.

Everybody shares the project's [free allowance](https://firebase.google.com/docs/firestore/quotas) of 50,000 reads a day. The apps therefore look for news every two minutes while in use and every half hour otherwise, and leave out session logs. Watch the usage in the console.

## Making a release

1. Set `MARKETING_VERSION` in `apple/Config/Product.xcconfig`, raise `CURRENT_PROJECT_VERSION`, and write down the changes in `CHANGELOG.md`.
2. Run `python3 scripts/licenses.py` if dependencies changed.
3. Raise `version` in `desktop/Cargo.toml` and `android/native/Cargo.toml` too. Run `scripts/build-core.sh all`, `scripts/build-hub.sh` and `npm run core` in `web/`, then `scripts/release-mac.sh`, `-ios.sh`, `-windows.sh`, `-linux.sh` and `-android.sh`. Each builds in the Firebase project of `.env`, and stops if anything else of yours, such as your home folder or team, got into a file.
4. Tag the commit and upload what is in `build/release`:

   ```sh
   git tag v0.15.0 && git push origin v0.15.0
   gh release create v0.15.0 build/release/*0.15.0* build/release/SHA256SUMS build/release/update.json build/release/update.json.sig --title "Keymoor 0.15.0" --notes-file build/release/notes.md
   ```

### The release key

From 0.16.0 on, the Mac, Windows, Linux and Android apps update themselves, and the iPhone and iPad app says when a new version is out. They read `update.json` from the latest release, which lists each file with its size and SHA-256, and take it only if `update.json.sig` was made with the release key. The public half of that key is in `core/crates/update/release.pub` and is built into every app; an app built while that file is empty never offers an update.

Make the key once, outside the repository, and back the file up somewhere safe. Without it, no installed app can be updated again, and a new key only works for apps installed after it:

```sh
cargo run --manifest-path core/Cargo.toml -p update --bin release-key -- new ~/keymoor-release.key
```

Commit the changed `release.pub`, and put `RELEASE_KEY=~/keymoor-release.key` into `.env`. Each `scripts/release-*.sh` then writes and signs `update.json` for the files of its version in `build/release`. To sign by hand:

```sh
cargo run --manifest-path core/Cargo.toml -p update --bin release-key -- sign ~/keymoor-release.key build/release 0.16.0
```

Android only installs an update that is signed with the same Android key as the installed app, so keep that key, `build/android/test.keystore` or your own, the same for every release.
