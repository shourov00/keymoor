# Keeps this machine reachable with Keymoor, through your own server. It only calls out.
$d = Split-Path -Parent $MyInvocation.MyCommand.Path
if (Test-Path "$d\gone") { exit 0 }
$to = Get-Content "$d\to.json" -Raw | ConvertFrom-Json
$pause = 5
while ($true) {
  $began = Get-Date
  '' | Set-Content "$d\out"
  Remove-Item "$d\err" -Force -ErrorAction SilentlyContinue
  $i = New-Object Diagnostics.ProcessStartInfo $to.ssh
  $i.Arguments = "-F none -T -E `"$d\err`" -i `"$d\key`" -p $($to.port) -R localhost:$($to.door):127.0.0.1:$($to.sshd) -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes -o StrictHostKeyChecking=yes -o HostKeyAlias=keymoor-server -o `"UserKnownHostsFile=\`"$($d.Replace('\', '/'))/known_hosts\`"`" -o GlobalKnownHostsFile=none -o ExitOnForwardFailure=yes -o ConnectTimeout=20 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 keymoor-link@$($to.host) present"
  $i.UseShellExecute = $false; $i.CreateNoWindow = $true; $i.RedirectStandardInput = $true; $i.RedirectStandardOutput = $true
  $p = [Diagnostics.Process]::Start($i)
  $line = $p.StandardOutput.ReadLineAsync(); $wait = 3000; $gone = $false
  while (-not $p.WaitForExit($wait)) {
    $wait = 1000; $n = ($n + 1) % 10
    if ($n -eq 1) { try { $p.StandardInput.Write("`n"); $p.StandardInput.Flush() } catch {} }
    while ($line.IsCompleted -and $line.Result -ne $null) {
      if ($line.Result -eq 'here') { 'here' | Set-Content "$d\out" }
      if ($line.Result -eq 'gone') { $gone = $true }
      $line = $p.StandardOutput.ReadLineAsync()
    }
  }
  if ($gone -or $p.StandardOutput.ReadToEnd() -match '(?m)^gone\r?$') { '' | Set-Content "$d\gone"; exit 0 }
  if ((Get-Content "$d\err" -Raw -ErrorAction SilentlyContinue) -match 'Permission denied') {
    # Removed on the server. Knocking on would get this address banned there.
    $pause = 3600
  } elseif (((Get-Date) - $began).TotalSeconds -gt 60) { $pause = 5 } elseif ($pause -lt 60) { $pause *= 2 }
  Start-Sleep $pause
}
