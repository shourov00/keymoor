# Account server

Optional. The app works without it. It is needed for: signing in with Google, sync without iCloud, shared vaults, shared terminals and the public key page. It stores sealed records only; the keys stay on the devices.

One process, one SQLite file. Put it behind a reverse proxy that provides HTTPS and passes WebSockets on (`/v1/shares`), and back up the file with `sqlite3 server.db ".backup copy.db"`.

| Variable | Meaning |
|---|---|
| `APPLE_AUDIENCES` | Bundle ids of the app, separated by commas |
| `GOOGLE_AUDIENCES` | Google OAuth client ids of the app |
| `APPLE_TEAM_ID`, `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY_FILE` | A "Sign in with Apple" key. With it, deleting an account also withdraws the sign-in at Apple, which App Review expects |
| `APP_NAME`, `APP_SCHEME`, `APP_IDS` | For invitation links: the name shown, the app's URL scheme, and `TEAMID.bundle.id` |
| `DATABASE`, `LISTEN` | Default `server.db` and `127.0.0.1:8080` |
| `TRUST_PROXY=1` | Set it behind a reverse proxy, so limits count per person and not for the proxy |
| `QUOTA_MB` | Storage per account, 500 by default |
