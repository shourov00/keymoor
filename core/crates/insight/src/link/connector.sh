export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin:/usr/local/bin"; umask 077
n=keymoor-connector; unit=/etc/systemd/system/$n.service; plist=/Library/LaunchDaemons/com.kodescape.keymoor.connector.plist
fail() { echo "$1" >&2; exit 4; }
[ "$(id -u)" = 0 ] || fail 'permission denied'
os=$(uname -s)
case $os in
Linux) d=/var/lib/$n; [ -d /run/systemd/system ] || fail 'the connector needs systemd, which this machine does not use' ;;
Darwin) d='/Library/Application Support/Keymoor Connector' ;;
*) fail "the connector does not run on $os" ;;
esac

end() {
  if [ $os = Linux ]; then
    [ ! -e $unit ] || { systemctl disable -q --now $n; rm -f $unit; systemctl daemon-reload; }
    ! id $n >/dev/null 2>&1 || userdel $n 2>/dev/null
  else
    [ ! -e $plist ] || { launchctl bootout system $plist 2>/dev/null; rm -f $plist; }
  fi
  rm -rf "$d"
}
offer() { # port of its own SSH service, account
  command -v ssh >/dev/null && command -v ssh-keyscan >/dev/null || fail 'the program ssh is missing on this machine; install openssh-client first'
  keys=$(ssh-keyscan -T 5 -p "$1" 127.0.0.1 2>/dev/null | sed -n 's/^[^# ][^ ]* /hostkey /p')
  [ -n "$keys" ] || fail "no SSH service answers on port $1 of this machine; turn it on first"
  end; mkdir -p "$d" && ssh-keygen -q -t ed25519 -N '' -C keymoor -f "$d/key" </dev/null || fail 'the key could not be made'
  if [ $os = Linux ]; then s=$(. /etc/os-release 2>/dev/null; echo "${PRETTY_NAME:-Linux}"); h=$(hostname 2>/dev/null || cat /proc/sys/kernel/hostname)
  else s="$(sw_vers -productName) $(sw_vers -productVersion)"; h=$(scutil --get ComputerName 2>/dev/null || hostname); fi
  echo "name $h"; echo "system $s"; echo "user $2"; echo "sshd $1"; echo "key $(cut -d ' ' -f 1,2 "$d/key.pub")"; echo "$keys"
}
known() { printf '%s\n' "$1" | sed 's/^/keymoor-server /' > "$d/known_hosts"; }
begin() { # server, its port, its keys, port there, port here
  known "$3"
  printf "host='%s'\nport=%s\ndoor=%s\nsshd=%s\n" "$1" "$2" "$4" "$5" > "$d/to"
  printf %s "$run" > "$d/run"; : > "$d/out"; : > "$d/err"
  if [ $os = Linux ]; then
    id $n >/dev/null 2>&1 || useradd -r -M -d $d -s /usr/sbin/nologin $n || fail 'the account for the connector could not be made'
    chown -R $n $d
    printf %s "$service" > $unit; chmod 644 $unit
    systemctl daemon-reload; systemctl enable -q $n; systemctl restart $n
  else
    who=${SUDO_USER:-root}; chown -R "$who" "$d"
    printf %s "$job" | sed "s/@USER@/$who/" > $plist; chmod 644 $plist
    launchctl bootstrap system $plist
  fi
  i=0; until grep -qsx here "$d/out"; do
    i=$((i + 1)); [ $i -lt 40 ] || { why=$(grep -v '^$' "$d/err" | tail -n 1); end; fail "this machine did not get through to the server: ${why:-no answer}"; }
    sleep 1
  done
}
