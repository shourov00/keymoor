$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
$d = "$env:ProgramData\Keymoor Connector"; $task = 'Keymoor Connector'
function fail($why) { [Console]::Error.WriteLine($why); exit 4 }
$me = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not (New-Object Security.Principal.WindowsPrincipal $me).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { fail 'this needs an administrator of the Windows machine' }
$ssh = Get-Command ssh.exe -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
if (-not $ssh) { $ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe" }
$tools = Split-Path -Parent $ssh

# PowerShell changes how it passes quotes from one version to the next.
function start-program($file, $arguments, $text) {
  $i = New-Object Diagnostics.ProcessStartInfo $file
  $i.Arguments = $arguments; $i.UseShellExecute = $false; $i.CreateNoWindow = $true
  $i.RedirectStandardInput = $true; $i.RedirectStandardOutput = $true; $i.RedirectStandardError = $true
  $p = [Diagnostics.Process]::Start($i)
  $err = $p.StandardError.ReadToEndAsync()
  if ($text) { $p.StandardInput.Write($text) }
  $p.StandardInput.Close()
  $out = $p.StandardOutput.ReadToEnd(); $p.WaitForExit()
  @{ out = $out; err = $err.Result; code = $p.ExitCode }
}
function write-text($name, $text) { [IO.File]::WriteAllText("$d\$name", $text, (New-Object Text.UTF8Encoding $false)) }
# Closed to everybody but the system and administrators; ssh refuses the key otherwise.
function close-file($path) { icacls $path /inheritance:r /grant:r '*S-1-5-18:F' '*S-1-5-32-544:F' | Out-Null; icacls $path /setowner '*S-1-5-32-544' | Out-Null }

function end-connector {
  if (Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue) {
    Stop-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName $task -Confirm:$false
  }
  Get-CimInstance Win32_Process -Filter "Name='ssh.exe'" | Where-Object { $_.CommandLine -like '*Keymoor Connector*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  if (Test-Path $d) { Start-Sleep 1; Remove-Item $d -Recurse -Force }
}
function get-offer($port, $user) {
  if (-not (Test-Path "$tools\ssh-keyscan.exe") -or -not (Test-Path $ssh)) { fail 'the program ssh is missing on this machine; add the Windows feature OpenSSH Client first' }
  $keys = (start-program "$tools\ssh-keyscan.exe" "-T 5 -p $port 127.0.0.1").out -split "`r?`n" | Where-Object { $_ -match '^[^# ]\S* (\S+ \S+)' } | ForEach-Object { 'hostkey ' + ($_ -replace '^\S+ ', '') }
  if (-not $keys) { fail "no SSH service answers on port $port of this machine; turn on the Windows feature OpenSSH Server first" }
  end-connector
  New-Item -ItemType Directory -Force $d | Out-Null
  icacls $d /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
  $made = start-program "$tools\ssh-keygen.exe" "-q -t ed25519 -N `"`" -C keymoor -f `"$d\key`""
  if ($made.code -ne 0) { fail 'the key could not be made' }
  close-file "$d\key"
  $public = ((Get-Content "$d\key.pub" -Raw).Trim() -split ' ')[0..1] -join ' '
  @("name $env:COMPUTERNAME", "system $((Get-CimInstance Win32_OperatingSystem).Caption)", "user $user", "sshd $port", "key $public") + $keys
}
function set-known($keys) { write-text 'known_hosts' ((($keys -split "`n") | ForEach-Object { "keymoor-server $_" }) -join "`n") + "`n" }
function start-connector($server, $port, $keys, $door, $sshd) {
  set-known $keys
  write-text 'to.json' (@{ ssh = $ssh; host = $server; port = $port; door = $door; sshd = $sshd } | ConvertTo-Json)
  write-text 'run.ps1' $run
  $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$d\run.ps1`""
  $when = @((New-ScheduledTaskTrigger -AtStartup), (New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 5)))
  $how = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::Zero)
  Register-ScheduledTask -TaskName $task -Description 'Reach this machine with Keymoor, through your own server' -Action $action -Trigger $when -Settings $how -User 'SYSTEM' -RunLevel Highest -Force | Out-Null
  Start-ScheduledTask -TaskName $task
  for ($i = 0; -not ((Get-Content "$d\out" -Raw -ErrorAction SilentlyContinue) -match 'here'); $i++) {
    if ($i -ge 40) {
      $why = Get-Content "$d\err" -ErrorAction SilentlyContinue | Where-Object { $_ } | Select-Object -Last 1
      end-connector
      fail "this machine did not get through to the server: $(if ($why) { $why } else { 'no answer' })"
    }
    Start-Sleep 1
  }
}
