export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"; umask 022
u=keymoor-link; d=/var/lib/$u; b=/usr/local/bin/$u; k=$d/.ssh/authorized_keys
c=/etc/ssh/sshd_config; f=/etc/ssh/sshd_config.d/00-$u.conf
fail() { echo "$1" >&2; exit 4; }
root() { [ "$(id -u)" = 0 ] || fail 'permission denied'; }
again() { systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || service ssh reload 2>/dev/null || service sshd reload 2>/dev/null || kill -HUP "$(cat /run/sshd.pid 2>/dev/null)" 2>/dev/null; }
rule() { sshd -T -C "user=$1,host=localhost,addr=127.0.0.1" 2>/dev/null | awk -v k="$2" '$1 == k { $1 = ""; print tolower(substr($0, 2)) }'; }
busy() { cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | grep -qiE "^ *[0-9]+: [0-9A-F]+:$(printf %04X "$1") [0-9A-F]+:0000 0A"; }
keep() { cat > "$k.new" && chmod 644 "$k.new" && mv -f "$k.new" "$k" && { restorecon "$k" 2>/dev/null; true; } || fail 'the list of machines could not be saved'; }
without() { grep -v " $1\$" "$k"; true; }

look() {
  echo "system $(uname -s)"; echo "now $(date +%s)"
  [ -d $d/machines ] || return 0
  echo "version $(sed -n 's/^# version //p' $b)"
  for m in $d/machines/*; do
    [ -f "$m" ] || continue
    i=${m##*/}; echo "@machine $i"; cat "$m"
    [ -f "$d/seen/$i" ] && echo "seen $(stat -c %Y "$d/seen/$i") $(head -c 40 "$d/seen/$i")"
  done
  for w in $d/waiting/*; do
    i=${w##*/}; [ -f "$w" ] && [ -e "$d/invites/$i" ] && [ ! -e "$d/accepted/$i" ] || continue
    echo "@asking $i"; head -c 4096 "$w" | sed 's/^/> /'; echo
  done
  true
}
open() {
  root
  [ "$(uname -s)" = Linux ] || fail 'private access needs a server with Linux'
  command -v sshd >/dev/null || fail 'the SSH service of this server is not OpenSSH'
  case $(rule "${SUDO_USER:-root}" allowtcpforwarding) in no | remote) fail 'the SSH settings of this server do not let you connect through it (AllowTcpForwarding)' ;; esac
  id $u >/dev/null 2>&1 || useradd -r -U -M -d $d -s /bin/sh $u 2>/dev/null || { addgroup -S $u && adduser -S -D -H -h $d -s /bin/sh -G $u $u; } >/dev/null 2>&1 || fail 'the account for the machines could not be made'
  # Not locked, which sshd may refuse, but no password fits.
  echo "$u:*" | chpasswd -e 2>/dev/null || usermod -p '*' $u 2>/dev/null
  mkdir -p /usr/local/bin $d/.ssh $d/machines $d/accepted $d/gone $d/invites $d/seen $d/waiting && chown root $d $d/.ssh && chmod 755 $d $d/.ssh && chown $u $d/seen $d/waiting || fail 'the folder for the machines could not be made'
  [ -e $k ] || : > $k
  printf %s "$door" > $b.new && chmod 755 $b.new && mv -f $b.new $b || fail 'the program could not be saved on the server'
  if [ -d /etc/ssh/sshd_config.d ] && grep -qiE '^[[:space:]]*include[[:space:]].*sshd_config\.d' $c; then
    if [ "$(cat $f 2>/dev/null)" = "$(printf %s "$rules")" ]; then :
    elif printf %s "$rules" > $f && sshd -t 2>/dev/null; then again
    else rm -f $f; fail 'the SSH service did not accept the new settings, so they are gone again'
    fi
  fi
  restorecon -R $d $b 2>/dev/null
  case $(rule $u allowtcpforwarding) in yes | all | remote) ;; *) fail 'the SSH settings of this server do not let machines connect through it (AllowTcpForwarding)' ;; esac
  [ "$(rule $u gatewayports)" != yes ] || fail 'the SSH settings of this server would show your machines to everybody (GatewayPorts)'
  a=$(rule $u allowusers); [ -z "$a" ] || echo "$a" | grep -qx $u || fail "only some accounts may log in to this server; add $u to AllowUsers"
  a=$(rule $u allowgroups); [ -z "$a" ] || echo "$a" | grep -qx $u || fail "only some groups may log in to this server; add $u to AllowGroups"
  sshd -T 2>/dev/null | sed -n 's/^hostkey //p' | while read -r h; do [ -r "$h.pub" ] && echo "hostkey $(cut -d ' ' -f 1,2 "$h.pub")"; done
}
tidy() {
  find $d/invites -type f -mmin +60 2>/dev/null | while read -r i; do i=${i##*/}; uninvite "$i"; done
}
invite() { # id, key
  root; tidy
  : > "$d/invites/$1" || fail 'private access is not set up on this server'
  { cat $k; echo "restrict,command=\"exec $b ask $1\" $2 ask-$1"; } | keep
}
uninvite() {
  root
  without "ask-$1" | keep; rm -f "$d/invites/$1" "$d/waiting/$1" "$d/accepted/$1"
}
add() { # id, key, name, system, user
  root; [ -d $d/machines ] || fail 'private access is not set up on this server'
  while :; do
    p=$((20000 + $(od -An -N2 -tu2 /dev/urandom) % 12000))
    busy $p || grep -qsx "port $p" $d/machines/* || break
  done
  rm -f "$d/seen/$1" "$d/gone/$1"
  printf 'name %s\nsystem %s\nuser %s\nport %s\nadded %s\n' "$3" "$4" "$5" $p "$(date +%s)" > "$d/machines/$1" || fail 'the machine could not be saved'
  { without "$1"; echo "restrict,port-forwarding,permitopen=\"127.0.0.1:1\",permitlisten=\"localhost:$p\",command=\"exec $b present $1\" $2 $1"; } | keep
  [ -e "$d/invites/$1" ] && echo "port $p" > "$d/accepted/$1"
  echo "port $p"
}
drop() {
  root
  without "$1" | keep; : > "$d/gone/$1"
  n=0; while grep -qs '^on' "$d/seen/$1" && [ $(($(date +%s) - $(stat -c %Y "$d/seen/$1"))) -lt 45 ] && [ $n -lt 10 ]; do sleep 1; n=$((n + 1)); done
  rm -f "$d/machines/$1" "$d/seen/$1" "$d/seen/.$1".* "$d/gone/$1"
}
close() {
  root
  rm -f $k $f; again
  pkill -u $u 2>/dev/null; sleep 1
  userdel $u 2>/dev/null || deluser $u 2>/dev/null; groupdel $u 2>/dev/null
  rm -f $b; rm -rf /var/lib/keymoor-link
  [ ! -e $d ] || fail 'private access could not be removed completely'
}
