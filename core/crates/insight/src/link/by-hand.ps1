$at = 22
$settings = "$env:ProgramData\ssh\sshd_config"
if (Test-Path $settings) { $found = Select-String -Path $settings -Pattern '^\s*Port\s+(\d+)' | Select-Object -First 1; if ($found) { $at = [int]$found.Matches[0].Groups[1].Value } }
$offer = get-offer $at $env:USERNAME
set-known $server_keys
write-text 'ask' $invite; close-file "$d\ask"
$print = (start-program "$tools\ssh-keygen.exe" "-lf `"$d\key.pub`"").out
$code = if ($print -match 'SHA256:(.{4})(.{4})') { "$($Matches[1]) $($Matches[2])" }
Write-Host "`nApprove this machine in Keymoor. It shows this code:`n`n    $code`n"
$r = start-program $ssh "-F none -T -i `"$d\ask`" -p $server_port -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes -o StrictHostKeyChecking=yes -o HostKeyAlias=keymoor-server -o `"UserKnownHostsFile=\`"$($d.Replace('\', '/'))/known_hosts\`"`" -o GlobalKnownHostsFile=none -o ConnectTimeout=20 -o ServerAliveInterval=15 keymoor-link@$server ask" (($offer -join "`n") + "`n")
Remove-Item "$d\ask" -Force
$last = $r.out -split "`r?`n" | Where-Object { $_ -and $_ -ne '.' } | Select-Object -Last 1
switch -Regex ($last) {
  '^port (\d+)$' { start-connector $server $server_port $server_keys ([int]$Matches[1]) $at; Write-Host 'Done. You can reach this machine with Keymoor now.' }
  '^late$' { end-connector; fail 'this invitation is too old; get a new one in Keymoor' }
  '^used$' { end-connector; fail 'this invitation was used already; get a new one in Keymoor' }
  '^refused$' { end-connector; fail 'the machine was not approved' }
  default { $why = $r.err.Trim() -split "`r?`n" | Select-Object -Last 1; end-connector; fail "this machine did not get through to the server: $(if ($why) { $why } else { 'no answer' })" }
}
