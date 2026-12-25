# Building

| Folder | What it is |
|---|---|
| `core/` | Rust: connections, files, forwarding, encryption, database, merging. `core/crates/hub` is the program behind the web version and the monitor, `core/crates/server` the optional account server |
| `web/` | The web version. Encryption and SSH run in the browser, as WebAssembly |
| `apple/App`, `apple/Widgets`, `apple/Files` | The screens of the Mac, iPad and iPhone app, and everything that talks to Apple's systems |
| `apple/Packages/AppLogic` | How the app behaves, without screens, so it can be tested alone |
| `design/` | Colours and sizes of all versions. `node design/build.mjs` writes them into the web version and the app |
| `services/firebase` | The Firestore rules that let only one account in |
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
| `App (download)` | The Mac app on the releases page, without a developer's signature |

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

## The web version

See [Web version and monitor](Web-and-monitor.md). To build in your Firebase project, copy `web/.env.example` to `web/.env.local`. While working on it, run the hub and `cd web && npm run dev`.

## Tests

```sh
cd core && cargo test --workspace      # needs the programs listed in .github/workflows/core.yml
(cd core && cargo build -p hub) && (cd web && npm run core && npm test)
scripts/build-core.sh linux && swift test --package-path apple/Packages/AppLogic      # on Linux
scripts/build-app.sh ipad && scripts/build-app.sh mac && scripts/test-app.sh          # walks through the app
scripts/test-hub.sh                    # needs Docker: installs the hub on a server that is thrown away
scripts/test-guard.sh                  # needs Docker: looks at how that server is locked, and locks it better
```

On a Mac, a few tests fail because they need Linux or a newer `bash` than the Mac's own.

The workflows in `.github` do not run by themselves. Start them by hand under Actions.

## Making a release

1. Set `MARKETING_VERSION` in `apple/Config/Product.xcconfig`, raise `CURRENT_PROJECT_VERSION`, and write down the changes in `CHANGELOG.md`.
2. Run `python3 scripts/licenses.py` if dependencies changed.
3. Run `scripts/build-core.sh all`, `scripts/build-hub.sh` and `scripts/release-mac.sh`. The last one stops if something of yours, such as your home folder or team, got into the app.
4. Tag the commit and upload what is in `build/release`:

   ```sh
   git tag v0.9.0 && git push origin v0.9.0
   gh release create v0.9.0 build/release/*.dmg build/release/SHA256SUMS --title "Kodescape Shell 0.9.0" --notes-file build/release/notes.md
   ```
