# Privacy and security

## What leaves your device

| What | Where to | When |
|---|---|---|
| SSH, SFTP, Mosh, Telnet | The server you chose | When you connect |
| The encrypted vault, your email address, the names of your devices | Our Firebase project at Google, or your own | Only if you sign in to sync |
| The encrypted vault | Your iCloud | Only if you switch on iCloud sync, in a build of your own |
| Addresses to check, tokens for messages | Your own hub | Only if you use the monitor |
| Your question, and the output you want explained | Anthropic or OpenAI, with your own API key | Only when you use the assistant |
| The access key of a cloud account | AWS, DigitalOcean or Azure | Only when you fetch hosts from it |
| Five characters of a password's hash | haveibeenpwned.com | Only when you ask for the leak check |

There is no usage data and no crash report. We run nothing else than that Firebase project, and without sync the app never contacts it.

We use your email address only to tell accounts apart, and give nothing to anybody. **Delete My Account** in the sync settings deletes the vault, the list of devices and the account. [More about sync](Sync.md)

## The vault

- Every entry is encrypted on the device. The key is in the system's Keychain, or, in the browser and the apps for Windows and Android, stored so that the page cannot export it. On Linux the desktop's keyring guards it. A password on top is optional.
- Entries are tied to their place, so a sync service cannot swap, move or replay them unnoticed.
- The recovery key is the only way back if all devices are lost. We cannot reset it.

## Connections

- A new host key is shown to you before anything is sent. A changed one stops the connection.
- Old, weak algorithms are off until you switch them on for a single host.
- In the web version SSH runs in the browser. The hub sees encrypted bytes only.
- The Windows, Linux and Android apps bring their own hub. It listens on this device only and answers nobody without the app's key. Google signs you in within your browser, which hands the result to the app through a one-time address.
- The hub inside these apps also opens ports, local terminals and serial ports, reads Termius and asks a plugged-in security key, for the window of the app only. A hub on a server has none of this.
- Telnet encrypts nothing. In the web version the hub could read it too.

## Import and export

Files of other apps are read on your device. An export with passwords and private keys is a plain file, which is why it asks for your vault's password, Touch ID or Face ID first, if you use one.

## What the app changes on your servers

Looking changes nothing and installs nothing. These do change a server, and only when you press them: installing a key, the fixes on the Security tab, blocking an address, installing the monitor, the small script behind it, the Wazuh agent, and [private access](Private-access.md), which adds an account and a rule for SSH. "Allow Keys Only" is tried out first and taken back if the app cannot get in with a key.

## How it is tested

All importers, key readers, record formats and everything that reads terminal output are tested with damaged input. The connection code is tested against OpenSSH, Dropbear, Mosh and others.

**No outside review of the encryption has taken place.** Until then, treat this as a beta.

To report a weakness, see [SECURITY.md](../SECURITY.md).
