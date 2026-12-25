#!/bin/sh
# Keeps this machine reachable with Keymoor, through your own server. It only calls out.
d=${0%/*}; . "$d/to"; pause=5
[ ! -e "$d/gone" ] || exit 0
while :; do
  began=$(date +%s)
  { sleep 3; while echo; do sleep 10; done; } 2>/dev/null | ssh -F /dev/null -T -i "$d/key" -p "$port" -R "localhost:$door:127.0.0.1:$sshd" \
    -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes -o StrictHostKeyChecking=yes -o HostKeyAlias=keymoor-server \
    -o "UserKnownHostsFile=\"$d/known_hosts\"" -o GlobalKnownHostsFile=/dev/null -o ExitOnForwardFailure=yes \
    -o ConnectTimeout=20 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 "keymoor-link@$host" present > "$d/out" 2> "$d/err"
  grep -qx gone "$d/out" && { : > "$d/gone"; exit 0; }
  if grep -q 'Permission denied' "$d/err"; then
    # Removed on the server. Knocking on would get this address banned there.
    pause=3600
  elif [ $(($(date +%s) - began)) -gt 60 ]; then pause=5
  elif [ $pause -lt 60 ]; then pause=$((pause * 2)); fi
  sleep $pause
done
