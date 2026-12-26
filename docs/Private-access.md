# Private access

Reach a computer at home, or a server without a public address, from anywhere. No port is opened there, the router stays as it is, and there is no VPN to install.

> **New.** It was tested with Linux machines in Docker. The parts on macOS and Windows are written, but nobody has run them yet. Keep another way into your machines. [Features](Features.md) says what was tested.

## How it works

The machine calls one of your servers over SSH and holds the line. The app connects to that server and goes through the line to the machine's own SSH service. Everything uses the OpenSSH that is there already; nothing is downloaded.

1. **The server** gets an account named `keymoor-link`. It has no password and no shell, and each machine has a port of its own on it that only the server itself can reach.
2. **The machine** gets a small script that starts with it, calls the server and calls again when the line breaks.
3. **The app** saves the machine as a normal host that is reached through the server. Terminals, files, the dashboard and everything else work as usual, and the host syncs to your other devices.

SSH stays encrypted from your device to the machine. The server passes it on and cannot read it.

## Adding a machine

**Machines**, **Add a Machine**, then either

- choose one of your hosts, if this device reaches it now. The app sets up both sides, or
- choose **Another one, which I set up by hand**. The app shows a script to paste on the machine. It works once, for one hour, and can only ask to be let in. The machine shows a code; approve it in the app only if both codes are the same.

| | Needs |
|---|---|
| Server | Linux with systemd, a public address, administrator rights. The app has to reach it directly, not through a jump host or proxy |
| Machine | Linux with systemd, macOS with Remote Login, or Windows with OpenSSH Server; administrator rights |

## The list

<img src="images/machines.png" alt="Four machines reached through a server, three of them online, and a fifth that asks to be let in with a code">

It shows which machines are online, since when, or when they were last seen. A machine counts as offline about 45 seconds after its network breaks, and it can take a minute to come back. A machine that sleeps is offline.

## Good to know

- On the machine, every login that comes this way shows the address `127.0.0.1`. A tool there that blocks addresses, such as fail2ban, cannot tell your devices from each other.
- Whoever controls the server can cut the line and try passwords on the machine. Use keys there, not passwords.
- The list knows when a machine was added and seen. Who logged in is in the machine's own log.

## Undoing it

**Remove** on a machine takes away its key and its port on the server, and deletes its host in the app. The machine stops calling. The script stays behind as a small file that does nothing.

**End Private Access** on a server removes all its machines, the account and the rule in the settings of SSH.

| | Files |
|---|---|
| Server | `/usr/local/bin/keymoor-link`, `/var/lib/keymoor-link`, `/etc/ssh/sshd_config.d/00-keymoor-link.conf` |
| Linux machine | `/var/lib/keymoor-connector` and the service `keymoor-connector` |
| Mac | `/Library/Application Support/Keymoor Connector` and the job `com.kodescape.keymoor.connector` |
| Windows | `%ProgramData%\Keymoor Connector` and a scheduled task |
