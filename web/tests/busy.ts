// An SSH server on this machine that looks like a busy one: logs, visitors, logins, containers.
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Sshd } from "./world";

const q = (s: string) => `'${s.replaceAll("'", "'\\''")}'`;
function dice(seed = 7) {
  return () => (seed = (seed * 16807) % 2147483647) / 2147483647;
}
const month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const two = (n: number) => String(n).padStart(2, "0");
const stamp = (t: number) => { const d = new Date(t * 1000); return `${two(d.getUTCDate())}/${month[d.getUTCMonth()]}/${d.getUTCFullYear()}:${two(d.getUTCHours())}:${two(d.getUTCMinutes())}:${two(d.getUTCSeconds())} +0000`; };

export function requests(now: number, n = 4000) {
  const r = dice();
  const pages = ["/", "/", "/", "/pricing", "/blog/how-we-moved", "/api/session", "/api/orders", "/api/search?q=boots", "/assets/app.js", "/assets/app.css", "/login", "/images/hero.webp"];
  const agents = ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0 Safari/537.36", "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1", "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0", "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)"];
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    // More by day than by night.
    const at = now - 86400 * (1 - i / n) + Math.sin((i / n) * 6.28) * 5000;
    const [a, b] = [r(), r()];
    let page = pages[Math.floor(r() * pages.length)];
    let status = 200;
    if (a < 0.05) [page, status] = [["/wp-login.php", "/.env", "/old-page", "/favicon.ico"][Math.floor(b * 4)], 404];
    else if (page === "/api/orders" && (b < 0.12 || (i > n * 0.6 && i < n * 0.64))) status = b < 0.06 ? 502 : 500;
    else if (a > 0.95) status = 304;
    const time = (page.startsWith("/api/search") ? 0.6 + b * 1.8 : page.startsWith("/api") ? 0.05 + b * 0.3 : 0.002 + b * 0.02).toFixed(3);
    out.push(`${i % 9 === 0 ? "198.51.100.7" : `203.0.113.${Math.floor(r() * 220)}`} - - [${stamp(Math.min(at, now))}] "GET ${page} HTTP/2.0" ${status} ${Math.floor(400 + b * 40000)} "${b < 0.2 ? "https://news.example/" : "-"}" "${agents[Math.floor(a * 4)]}" ${time}`);
  }
  return out.join("\n") + "\n";
}

export async function busyServer() {
  const now = Math.floor(Date.now() / 1000);
  return Sshd.start((s) => {
    const bin = join(s.dir, "bin");
    const home = join(s.dir, "home");
    const logs = join(home, "logs");
    for (const d of [bin, logs]) mkdirSync(d, { recursive: true });
    const program = (name: string, text: string) => (writeFileSync(join(bin, name), "#!/bin/sh\n" + text), chmodSync(join(bin, name), 0o755));
    writeFileSync(join(logs, "shop.access.log"), requests(now));
    const app = ["INFO Listening on 0.0.0.0:8080", "INFO Connected to the database in 12 ms", 'INFO {"order":4411,"items":3,"total":87.5}', "WARN Payment provider answered after 2.4 s", "ERROR Order 4412 failed: connection reset by peer", "INFO Order 4413 paid", "DEBUG Cache: 312 hits, 9 misses"];
    writeFileSync(join(logs, "shop.log"), Array.from({ length: 240 }, (_, i) => `${new Date((now - (240 - i) * 11) * 1000).toISOString()} ${app[i % 7 === 4 && i % 5 ? 5 : i % 7]}`).join("\n") + "\n");
    const r = dice(3);
    const tries = Array.from({ length: 700 }, (_, i) => {
      const at = now - 86400 + i * 122;
      const from = `45.148.10.${[7, 7, 7, 21, 90][Math.floor(r() * 5)]}`;
      return i % 88 === 5
        ? `${at}.1 box sshd[${i + 100}]: Accepted publickey for deploy from 192.0.2.10 port 51${100 + i} ssh2: ED25519 SHA256:abc`
        : `${at}.1 box sshd[${i + 100}]: Failed password for ${["root", "invalid user admin", "invalid user test", "root", "invalid user oracle"][i % 5]} from ${from} port 4${1000 + i} ssh2`;
    }).join("\n");
    writeFileSync(join(s.dir, "logins"), tries + "\n");
    const entry = (i: number, p: string, name: string, m: string) => JSON.stringify({ __REALTIME_TIMESTAMP: String((now - 60 * i) * 1e6), PRIORITY: p, SYSLOG_IDENTIFIER: name, MESSAGE: m });
    writeFileSync(join(s.dir, "journal"), [entry(9, "6", "systemd", "Started nginx.service."), entry(6, "4", "kernel", "TCP: request_sock_TCP: Possible SYN flooding on port 443."), entry(3, "3", "nginx", "connect() failed (111: Connection refused) while connecting to upstream"), entry(1, "6", "CRON", "(root) CMD (run-parts /etc/cron.hourly)")].join("\n") + "\n");
    // `exec` keeps the process that waits the one that gets ended.
    program("journalctl", `case "$*" in *--help*) exit;; *short-unix*) cat ${q(join(s.dir, "logins"))};; *"-n 1 "*) echo yes;; *" -f"*) cat ${q(join(s.dir, "journal"))}; exec sleep 600;; *) cat ${q(join(s.dir, "journal"))};; esac\n`);
    program("docker", `case "$*" in
*"{{.State}}"*) printf 'a1\\tshop-web\\tshop:4.2\\trunning\\tUp 3 days (healthy)\\t0.0.0.0:443->8443/tcp\\tshop\\n'; printf 'a2\\tshop-db\\tpostgres:18\\trunning\\tUp 3 days\\t5432/tcp\\tshop\\n'; [ -e ${q(join(s.dir, "started"))} ] && printf 'a3\\tmailer\\tmailer:1\\trunning\\tUp 1 second\\t\\tshop\\n' || printf 'a3\\tmailer\\tmailer:1\\texited\\tExited (1) 2 hours ago\\t\\tshop\\n';;
ps*) printf 'shop-web\\nshop-db\\nmailer\\n';;
stats*) printf 'shop-web\\t12.41%%\\t312MiB / 7.6GiB\\nshop-db\\t3.02%%\\t1.1GiB / 7.6GiB\\n';;
start*) : > ${q(join(s.dir, "started"))};;
logs*) echo "2026-12-01T10:00:00.000000000Z GET /health 200"; exec sleep 600;;
esac\n`);
    // A table of its own: the tests never touch the one of this machine.
    program("crontab", `if [ "$1" = -l ]; then cat ${q(join(s.dir, "crontab"))}; else cat > ${q(join(s.dir, "crontab.new"))}; mv ${q(join(s.dir, "crontab.new"))} ${q(join(s.dir, "crontab"))}; fi\n`);
    program("ss", `printf 'tcp LISTEN 0 511 0.0.0.0:443 0.0.0.0:* users:(("nginx",pid=812,fd=6))\\ntcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=600,fd=3))\\ntcp LISTEN 0 244 127.0.0.1:5432 0.0.0.0:* users:(("postgres",pid=900,fd=5))\\n'\n`);
    return `SetEnv PATH=${bin}:/usr/bin:/bin HOME=${home}\n`;
  });
}
