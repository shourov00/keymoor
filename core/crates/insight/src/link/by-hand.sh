me=${SUDO_USER:-$(id -un)}
at=$(sshd -T 2>/dev/null | sed -n 's/^port //p' | head -n 1)
o=$(offer "${at:-22}" "$me") || exit 4
known "$server_keys"; printf %s "$invite" > "$d/ask"
echo; echo 'Approve this machine in Keymoor. It shows this code:'; echo
echo "    $(ssh-keygen -lf "$d/key.pub" | sed 's/.*SHA256:\(....\)\(....\).*/\1 \2/')"; echo
r=$(printf '%s\n' "$o" | ssh -F /dev/null -T -i "$d/ask" -p "$server_port" -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes -o StrictHostKeyChecking=yes \
  -o HostKeyAlias=keymoor-server -o "UserKnownHostsFile=\"$d/known_hosts\"" -o GlobalKnownHostsFile=/dev/null -o ConnectTimeout=20 -o ServerAliveInterval=15 \
  "keymoor-link@$server" ask 2> "$d/err" | grep -v '^\.$' | tail -n 1)
rm -f "$d/ask"
case $r in
'port '*) begin "$server" "$server_port" "$server_keys" "${r#port }" "${at:-22}"; echo 'Done. You can reach this machine with Keymoor now.' ;;
late) end; fail 'this invitation is too old; get a new one in Keymoor' ;;
used) end; fail 'this invitation was used already; get a new one in Keymoor' ;;
refused) end; fail 'the machine was not approved' ;;
*) why=$(tail -n 1 "$d/err"); end; fail "this machine did not get through to the server: ${why:-no answer}" ;;
esac
