# Web version and monitor

Both come from one program, the **hub**. It serves the web page, passes encrypted bytes between your browser and your servers, and checks your monitors around the clock.

## On your computer

You need [Rust](https://rustup.rs) (with `rustup`) and Node 22 or later, and on a Mac LLVM (`brew install llvm`).

```sh
cd web && npm ci && npm run core && npm run build && cd ..   # several minutes the first time
cd core && cargo build --release -p hub && cd ..
core/target/release/hub
```

The hub prints an address with a key at its end. Open it in your browser; the key signs the browser in. **Anyone with this address can use your hub.**

| Setting | Meaning |
|---|---|
| `HUB_LISTEN` | Address and port, `127.0.0.1:8484` if not set |
| `HUB_URL` | The address that the outside world uses, such as `https://hub.example.com` |
| `HUB_DATA` | Folder for its database, `hub-data` if not set. Back it up |
| `HUB_WEB` | Folder with the built web page, `web/dist` if not set |
| `HUB_RELAY_TO_ITSELF` | `1` lets the terminal reach the hub's own machine, `0` forbids it |
| `HUB_SHOW_KEY` | `0` keeps the address with the key out of what the hub prints |

## On a server, with a name

The monitor only works while the hub runs, and messages in the browser need HTTPS. A small server is enough, best with another provider than the servers it watches. You need a name that points to it.

```sh
docker build -f core/crates/hub/Dockerfile -t hub .
docker run -d --name hub --restart unless-stopped -v hub:/data -p 127.0.0.1:8484:8484 -e HUB_URL=https://hub.example.com hub
docker logs hub        # the address with the key
```

In front of it goes a web server that brings the certificate and passes on the `Host` header and WebSockets. With [Caddy](https://caddyserver.com) this is the whole configuration:

```
hub.example.com { reverse_proxy 127.0.0.1:8484 }
```

## From the app, without a name

In the app: Monitor, **Install on a Server…**, choose a server, Install. The app copies the hub over SSH and starts it. It works on Linux with systemd, on Intel, AMD and ARM, and needs root or `sudo`. No name and no open port are needed, because the app reaches the hub through SSH. Another device finds it by choosing the same server. Updating and removing are under Monitor, Notifications.

On the server it is the service `monitor-hub`: the program is `/usr/local/bin/monitor-hub`, its data is in `/var/lib/monitor-hub`, and it runs as a user of its own without rights.

Nobody but the app reaches such a hub. So it cannot serve the web version or a public status page, and it cannot take calls from jobs or reports from other servers. It does check whether other servers, their ports and websites are up.

In every app you can see the load, memory and disks of several servers: put a hub on each with Monitor, **Add Server…**. The servers then stand next to each other at the top of the page. Every hub has its own monitors and its own ways to tell people. If a server is gone for good, **Disconnect This Device…** takes it off the page without reaching it.

## What it can watch

Websites, ports, ping, DNS names, jobs that call in, and the load, memory and disks of a server. For a server it can also watch the security: a login from a new address, a login after many wrong tries, and changes to users, keys, open ports and a few system files. A small script on the server sends this once a minute; it runs as the administrator if you switch the security part on.

It can also watch the Docker or Podman containers of a server: switch on **A container stops or is unhealthy** for that server. The script then sends the name and state of each container, and you hear when one that ran stops, keeps restarting or fails its health check. A container that never ran, or that was removed, is not missed. The script asks Docker as the user it runs as, so that user has to be in the `docker` group, or the security part has to be on. A script put on a server by an older version does not send containers: put it on the server again.

It writes to you by email, Telegram, Slack, Discord, ntfy, webhook or a message in the browser.

## What the hub knows

It never gets your vault, SSH passwords or keys. It does store what it needs to work alone, readable to whoever controls that machine: the addresses it checks, and the tokens and passwords for sending messages.

## Wazuh

If you run a [Wazuh](https://wazuh.com) server, on another machine or in Docker, the Security tab of a server puts the Wazuh agent on it and points it at yours: **Connect to Wazuh…**. The hub does not replace a Wazuh server.
