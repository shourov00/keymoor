# Import and export

**Import** is on the Hosts page. Choose files, a folder or a ZIP archive; several programs at once are fine. The app finds out what each file is and shows what it found before anything is added. Hosts you already have stay as they are.

Everything is read on your device. Nothing is uploaded.

## Termius

On a Mac, Windows or Linux computer with Termius installed, **Read Termius** takes over hosts, groups, logins with their passwords, keys, snippets, port forwardings and known hosts. Termius keeps the key to its data in the password store of the system, so the system may ask for your permission. Nothing changes in Termius.

On a phone or tablet, and in the browser, no app may read the data of another one. Import on a computer and turn on [Sync](Sync.md), or export a CSV file in Termius and choose it here.

This was tried with a real Termius on the Mac only. An update of Termius may break it.

## Other programs

| Program | Where its files are | Passwords |
|---|---|---|
| Ansible | The inventory, as INI or YAML | If they stand there readable |
| Ásbrú Connection Manager | An exported `.yml`, or `~/.config/asbru/asbru.yml` | Yes |
| Cyberduck | The `.duck` files from its bookmarks folder | No, they are in the system's password store |
| electerm | Bookmarks, Export | If the file has them |
| FileZilla | File, Export, Site Manager entries, or `sitemanager.xml` | Yes, unless a master password protects them |
| FinalShell | The folder `conn` | Yes |
| iTerm2 | Settings, Profiles, Other Actions, Save All Profiles as JSON | No |
| MobaXterm | An export as `.mxtsessions`, or `MobaXterm.ini` | No |
| mRemoteNG | File, Export, or `confCons.xml` | Yes, with your master password if you set one |
| Muon, Snowflake | `session-store.json` | No |
| OpenSSH | The folder `.ssh` with config, keys and known hosts | It has none |
| PuTTY, KiTTY | An export of its registry key, `~/.putty`, or KiTTY's folder `Sessions` | No |
| Remmina | `~/.local/share/remmina`, and `~/.config/remmina/remmina.pref` for the passwords | Yes, unless they are in the system's password store |
| Royal TS, Royal TSX | The `.rtsz` document without encryption, or an export as JSON | If the file has them readable |
| SecureCRT | Tools, Export Settings, or the folder `Config` | From the folder, with your passphrase if you set one |
| SuperPuTTY | `Sessions.XML` | No |
| Tabby | `config.yaml` | From its vault, with the vault's password |
| Termix | Its export of hosts as JSON | If the file has them |
| Windows Terminal | Settings, Open JSON file | No |
| WindTerm | `user.sessions` | No |
| WinSCP | Tools, Export Configuration, or `WinSCP.ini` | Yes, unless a master password protects them |
| Xshell | An `.xts` export, or its folder `Sessions` | From an `.xts` export, otherwise with the master password |

A CSV table works for everything else. Its first line names the columns, such as `Label`, `Address`, `Port`, `Username`, `Password`, `Group` and `Tags`.

Key files that a program only points to are taken over if you choose them together with its files. The tests read samples that were made by hand after the known formats, not files from an installation of every program. If a file of yours is not understood, please open an issue, and take names, addresses and passwords out of it first.

## Export

**Export** is on the Hosts page of the Mac, iPhone and iPad apps under Import and Export, and in Settings in the others. **Everything** writes one archive with all formats of this list, and every key as a file of its own:

OpenSSH with its key files, CSV, JSON for this app, Ansible, electerm, FileZilla, iTerm2, `known_hosts`, PuTTY and KiTTY, Remmina, Royal TS and TSX, Tabby, Termix, and WinSCP.

For **Termius**, choose the CSV table and import it there under Import, CSV.

Passwords and private keys are left out unless you turn them on. The app then asks for the password of your vault, Touch ID or Face ID, if you use one. **Such a file is not encrypted.** Everybody who gets it can use your servers, so delete it as soon as you are done. For a safe copy, use the encrypted backup in Settings.
