//! Privacy: a report holds numbers and the server's name, no logs, commands or program names.
//! Only when the hub asks for them does it add the names and states of containers.
//! Security reports add user names, addresses, key fingerprints and ports, never secrets or file contents.

use crate::guard::{FACTS, LOGINS, UPDATES};
use crate::quote;

const FOLDER: &str = "$HOME/.config/hub-agent";
const MARK: &str = "# hub-agent";

/// What it sends is read by [`crate::Sampler`].
const AGENT: &str = r#"export LC_ALL=C PATH="$PATH:/usr/local/bin:/usr/bin:/bin:/usr/local/sbin:/usr/sbin:/sbin"
d=${0%/*}
send() { if command -v curl >/dev/null; then printf %s "$1" | curl -fsS -m 20 -H 'Content-Type: text/plain' --data-binary @- "$2"
else wget -q -T 20 -O - --header 'Content-Type: text/plain' --post-data "$1" "$2"; fi; }
body=$(exec 2>/dev/null
echo "@facts"
echo "host $(hostname || cat /proc/sys/kernel/hostname)"
echo "kernel $(uname -r)"
[ -r /etc/os-release ] && (. /etc/os-release; echo "system $PRETTY_NAME")
[ -e /var/run/reboot-required ] && echo "restart yes"
echo "@end"
echo "@uptime"; cat /proc/uptime /proc/loadavg
echo "@stat"; grep '^cpu' /proc/stat
echo "@memory"; grep -E '^(Mem|Swap|Buffers|Cached|SReclaimable|Shmem)' /proc/meminfo
echo "@net"; cat /proc/net/dev
echo "@disks"; cat /proc/diskstats
echo "@space"; $(command -v timeout >/dev/null && echo timeout 5) df -kPT
echo "@end"
if [ -e "$d/containers" ]; then
  echo "@containers"
  if c=$(command -v docker || command -v podman); then $(command -v timeout >/dev/null && echo timeout 10) $c ps -a --format '{{.Names}}	{{.State}}	{{.Status}}' || echo closed; else echo missing; fi
  echo "@end"
fi)
said=$(send "$body" "$url"); sent=$?
# The hub's answer says whether it wants the containers, from the next minute on.
if [ $sent = 0 ]; then case $said in *containers*) : > "$d/containers" ;; *) rm -f "$d/containers" ;; esac; fi
"#;
/// Logins every minute. The rest every five minutes, and updates once an hour because counting
/// them takes seconds. What it sends is read by [`crate::security_report`].
const SECURITY: [&str; 7] = [
    "more=$(exec 2>/dev/null\n",
    LOGINS,
    "m=$(date +%M); m=${m#0}\nif [ ! -e \"$d/seen\" ] || [ $((m % 5)) = 0 ]; then\n",
    FACTS,
    "if [ ! -e \"$d/seen\" ] || [ \"$m\" = 5 ]; then\n",
    UPDATES,
    "fi\nfi\n: > \"$d/seen\"\necho \"@end\")\nsend \"$more\" \"$url/security\" >/dev/null\n",
];

const REMOVE: &str = "if command -v crontab >/dev/null && crontab -l 2>/dev/null | grep -q '# hub-agent$'; then crontab -l | grep -v '# hub-agent$' | crontab -; fi\n\
    if [ \"$(id -u)\" = 0 ] && [ -e /etc/systemd/system/hub-agent.timer ]; then\n\
    systemctl disable -q --now hub-agent.timer; rm -f /etc/systemd/system/hub-agent.service /etc/systemd/system/hub-agent.timer; systemctl daemon-reload; fi\n\
    d=\"$HOME/.config/hub-agent\"; rm -f \"$d/agent.sh\" \"$d/cursor\" \"$d/offset\" \"$d/seen\" \"$d/containers\"; rmdir \"$d\" 2>/dev/null; true";

/// Run with `/bin/sh -c`. Sends once at the end, so that a wrong address is noticed now. By then
/// the timer is set up: the first word about the server's security already has it in.
pub fn install_agent(url: &str, security: bool) -> String {
    let more = if security { SECURITY.concat() } else { String::new() };
    let script = quote(&format!("#!/bin/sh\n# Tells your monitor every minute how busy this server is.\nurl={}\n{AGENT}{more}exit $sent\n", quote(url)));
    format!(
        "export LC_ALL=C PATH=\"$PATH:/usr/sbin:/sbin\"\n\
         [ -r /proc/stat ] || {{ echo 'this works on Linux only' >&2; exit 4; }}\n\
         command -v curl >/dev/null || command -v wget >/dev/null || {{ echo 'this needs curl or wget on the server' >&2; exit 4; }}\n\
         gone() {{ {REMOVE}; }}\n\
         umask 077; d=\"{FOLDER}\"; f=\"$d/agent.sh\"\n\
         mkdir -p \"$d\" && rm -f \"$d/seen\" && printf %s {script} > \"$f\" || exit 1\n\
         if command -v crontab >/dev/null; then\n\
         {{ crontab -l 2>/dev/null | grep -v '{MARK}$'; echo \"* * * * * /bin/sh '$f' >/dev/null 2>&1 {MARK}\"; }} | crontab - || exit 1\n\
         elif [ \"$(id -u)\" = 0 ] && [ -d /run/systemd/system ]; then\n\
         u=/etc/systemd/system/hub-agent\n\
         printf '[Unit]\\nDescription=Tells your monitor how busy this server is\\n[Service]\\nType=oneshot\\nExecStart=/bin/sh %s\\n' \"$f\" > $u.service &&\n\
         printf '[Unit]\\nDescription=Tells your monitor how busy this server is\\n[Timer]\\nOnCalendar=minutely\\n[Install]\\nWantedBy=timers.target\\n' > $u.timer &&\n\
         systemctl daemon-reload && systemctl enable -q --now hub-agent.timer || exit 1\n\
         else rm -f \"$f\"; echo 'this user has no way to run something every minute: cron is missing on the server' >&2; exit 4; fi\n\
         sh \"$f\" || {{ gone; echo 'the server cannot reach the monitor' >&2; exit 4; }}"
    )
}
pub fn remove_agent() -> String {
    format!("export LC_ALL=C PATH=\"$PATH:/usr/sbin:/sbin\"\n{REMOVE}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_valid_shell() {
        for s in [install_agent("https://hub.example/api/agent/it's", true), install_agent("http://x", false), remove_agent(), format!("url=x\n{AGENT}{}", SECURITY.concat())] {
            let r = std::process::Command::new("/bin/sh").args(["-n", "-c", &s]).output().unwrap();
            assert!(r.status.success(), "{}\n{s}", String::from_utf8_lossy(&r.stderr));
        }
    }
}
