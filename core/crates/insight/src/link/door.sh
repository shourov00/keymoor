#!/bin/sh
# version 1
# Lets your other machines connect through this server with Keymoor. sshd runs it, for the keys in
# /var/lib/keymoor-link/.ssh/authorized_keys, and those can do nothing else.
export LC_ALL=C
d=/var/lib/keymoor-link; id=$2
case $id in '' | *[!0-9a-f]*) exit 2 ;; esac
age() { echo $(($(date +%s) - $(stat -c %Y "$1" 2>/dev/null || echo 0))); }
case $1 in
present)
  # A machine that lost its network never says goodbye, and its port stays taken until this ends.
  line=$PPID; mine=$d/seen/.$id.$$; up=
  rm -f "$d/seen/.$id".*; : > "$mine"
  (while sleep 3; do
    [ -e "$d/gone/$id" ] && { echo gone; sleep 1; break; }
    [ -e "$mine" ] && [ "$(age "$mine")" -lt 40 ] || break
  done; kill "$line") &
  while read -r _; do
    [ -e "$mine" ] || break
    [ -n "$up" ] || { up=$(date +%s); echo here; }
    echo "on $up" > "$d/seen/$id"; : > "$mine"
  done
  kill $! 2>/dev/null
  [ -z "$up" ] || [ "$(cat "$d/seen/$id")" != "on $up" ] || echo off > "$d/seen/$id"
  rm -f "$mine" ;;
ask)
  [ "$(age "$d/invites/$id")" -lt 3600 ] || { echo late; exit 3; }
  t=$d/waiting/.$id.$$; head -c 4096 > "$t"
  ln "$t" "$d/waiting/$id" 2>/dev/null || { rm -f "$t"; echo used; exit 3; }
  rm -f "$t"; echo asked
  until [ -e "$d/accepted/$id" ]; do
    [ -e "$d/invites/$id" ] || { echo refused; exit 3; }
    [ "$(age "$d/invites/$id")" -lt 3600 ] || { echo late; exit 3; }
    echo .; sleep 2
  done
  cat "$d/accepted/$id" ;;
*) exit 2 ;;
esac
