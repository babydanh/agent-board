<#
  Tests for scripts/board-start.ps1 (task 1.4). No Pester needed; run with:
    pwsh -NoProfile -File scripts/board-start.test.ps1
  Only dry runs: the script is never allowed to start or stop a real board here.
  Exit code 0 when every assertion holds, 1 otherwise.
#>
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'board-start.ps1'
$repo = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $repo 'dist\cli.js'
$log = Join-Path (Join-Path $env:LOCALAPPDATA 'omp-control-room') 'board.log'
$ps = (Get-Process -Id $PID).Path
$node = (Get-Command node -ErrorAction Stop).Source
$q = '"'
$nl = [Environment]::NewLine
$failures = 0

# Without a -DryRun parameter the script (no CmdletBinding) would swallow the switch as an
# extra argument and start the real board, so refuse to run anything in that case.
$parsed = [System.Management.Automation.Language.Parser]::ParseFile($script, [ref]$null, [ref]$null)
$hasDryRun = $parsed.ParamBlock -and ($parsed.ParamBlock.Parameters | Where-Object { $_.Name.VariablePath.UserPath -eq 'DryRun' })
if (-not $hasDryRun) { Write-Host 'FAIL board-start.ps1 has no -DryRun parameter; not running the other checks.'; exit 1 }

function Check([string]$name, [bool]$ok, $detail = '') {
  if ($ok) { Write-Host "PASS $name" }
  else { Write-Host "FAIL $name $detail"; $script:failures++ }
}

# Runs the script as a child pwsh with -DryRun; returns the "Key: value" lines it prints as a
# hashtable plus the raw output and exit code. Env overrides apply to the child only.
function DryRun([string[]]$extra, [hashtable]$envVars = @{}) {
  $saved = @{}
  foreach ($k in $envVars.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    [Environment]::SetEnvironmentVariable($k, $envVars[$k])
  }
  try {
    $out = & $ps -NoProfile -File $script -DryRun @extra 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
  } finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
  }
  $map = @{}
  foreach ($line in $out) { if ($line -match '^(\w+): (.*)$') { $map[$Matches[1]] = $Matches[2] } }
  return @{ Map = $map; Out = ($out -join $nl); Code = $code }
}

$defaultHost = 'V:\cargo-target\pixel-agents\release\pixel-agents.exe'

# --- node engine: command line unchanged ---
$r = DryRun @()
$expected = "cmd.exe /d /c $q$q$node$q $q$cli$q --port 3197 --hide-token >> $q$log$q 2>&1$q"
Check 'node: exit 0' ($r.Code -eq 0) $r.Out
Check 'node: engine is node by default' ($r.Map['Engine'] -eq 'node') $r.Out
Check 'node: command line unchanged' ($r.Map['CommandLine'] -eq $expected) "got: $($r.Map['CommandLine'])"
Check 'node: working directory is the repo' ($r.Map['CurrentDirectory'] -eq $repo) $r.Out

$r = DryRun @('-Engine', 'node', '-Port', '4001', '-RotateToken')
Check 'node: port and --rotate-token' ($r.Map['CommandLine'] -like '*--port 4001 --hide-token --rotate-token >> *') $r.Map['CommandLine']

# --- host engine ---
$r = DryRun @('-Engine', 'host') @{ PIXEL_AGENTS_HOST_EXE = $null }
$cmd = $r.Map['CommandLine']
Check 'host: exit 0' ($r.Code -eq 0) $r.Out
Check 'host: default exe path' ($cmd -like "*$q$defaultHost$q --port 3197 --hide-token$q") $cmd
Check 'host: no --rotate-token unless asked' ($cmd -notlike '*--rotate-token*') $cmd
Check 'host: no >> board.log redirect (the host logs itself)' (($cmd -notmatch '>>') -and ($cmd -notmatch '2>&1')) $cmd
Check 'host: node path handed over by env' ($cmd -like "*set $($q)PIXEL_AGENTS_NODE=$node$q*") $cmd
Check 'host: cli.js path handed over by env' ($cmd -like "*set $($q)PIXEL_AGENTS_CLI_JS=$cli$q*") $cmd
Check 'host: working directory is the repo' ($r.Map['CurrentDirectory'] -eq $repo) $r.Out

$r = DryRun @('-Engine', 'host', '-Port', '4002', '-RotateToken')
Check 'host: port and --rotate-token' ($r.Map['CommandLine'] -like '*--port 4002 --hide-token --rotate-token"') $r.Map['CommandLine']

$envExe = 'D:\x\env-host.exe'
$r = DryRun @('-Engine', 'host') @{ PIXEL_AGENTS_HOST_EXE = $envExe }
Check 'host: env PIXEL_AGENTS_HOST_EXE overrides the default' ($r.Map['CommandLine'] -like "*$q$envExe$q --port*") $r.Map['CommandLine']

$r = DryRun @('-Engine', 'host', '-HostExe', 'E:\y\param-host.exe') @{ PIXEL_AGENTS_HOST_EXE = $envExe }
Check 'host: -HostExe beats the env' ($r.Map['CommandLine'] -like '*"E:\y\param-host.exe" --port*') $r.Map['CommandLine']
Check 'host: match name is the exe name' ($r.Map['MatchName'] -eq 'param-host.exe') $r.Out

# --- rust engine: the host exe serves the board itself; it writes no board.log, so the script redirects ---
$r = DryRun @('-Engine', 'rust', '-HostExe', 'E:\y\param-host.exe', '-Port', '4004', '-RotateToken')
$cmd = $r.Map['CommandLine']
Check 'rust: exit 0' ($r.Code -eq 0) $r.Out
Check 'rust: engine flag, port, --rotate-token and log redirect' ($cmd -like "*$($q)E:\y\param-host.exe$q --engine rust --port 4004 --hide-token --rotate-token >> $q$log$q 2>&1$q") $cmd
Check 'rust: node path handed over by env' ($cmd -like "*set $($q)PIXEL_AGENTS_NODE=$node$q*") $cmd
Check 'rust: cli.js path handed over by env' ($cmd -like "*set $($q)PIXEL_AGENTS_CLI_JS=$cli$q*") $cmd
$r = DryRun @('-Engine', 'host')
Check 'host: no --engine flag' ($r.Map['CommandLine'] -notlike '*--engine*') $r.Map['CommandLine']

$r = DryRun @('-Engine', 'bogus')
Check 'bogus engine is rejected' ($r.Code -ne 0) $r.Out

# --- the host command line really runs under cmd.exe (quoting, env, spaces in the exe path) ---
if ($env:OS -eq 'Windows_NT') {
  $dir = Join-Path ([IO.Path]::GetTempPath()) "board start test $PID"
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  try {
    $fake = Join-Path $dir 'fake host.cmd'
    $body = @('@echo off', 'echo ARGS=%*', 'echo NODE=%PIXEL_AGENTS_NODE%', 'echo CLI=%PIXEL_AGENTS_CLI_JS%')
    Set-Content -Path $fake -Value $body -Encoding ascii
    $r = DryRun @('-Engine', 'host', '-HostExe', $fake, '-Port', '4003')
    $text = (& cmd.exe /c $r.Map['CommandLine'] 2>&1) -join $nl
    Check 'host: cmd runs the line, flags arrive' ($text -match 'ARGS=--port 4003 --hide-token') $text
    Check 'host: cmd passes PIXEL_AGENTS_NODE' ($text.Contains("NODE=$node")) $text
    Check 'host: cmd passes PIXEL_AGENTS_CLI_JS' ($text.Contains("CLI=$cli")) $text
  } finally { Remove-Item -Recurse -Force $dir }
}

# --- process matching by exe name (Get-StopTarget, extracted from the script) ---
$ast = [System.Management.Automation.Language.Parser]::ParseFile($script, [ref]$null, [ref]$null)
$fn = $ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq 'Get-StopTarget' }, $true) | Select-Object -First 1
Check 'Get-StopTarget exists in the script' ($null -ne $fn)
if ($fn) {
  $hostExe = $defaultHost
  $hostName = [IO.Path]::GetFileName($hostExe)
  Invoke-Expression $fn.Extent.Text
  function P($name, $procId, $cmdLine = $null) { [pscustomobject]@{ Name = $name; ProcessId = $procId; CommandLine = $cmdLine } }
  $ownNode = P 'node.exe' 10 "cmd /c node.exe $q$cli$q --port 3197"
  $ownNodeBare = P 'node.exe' 10 "node.exe $cli --port 3197"
  $foreignNode = P 'node.exe' 11 'node.exe C:\other\app.js'
  $hostProc = P 'pixel-agents.exe' 20 'pixel-agents.exe --port 3197'
  Check 'stop: node board, no parent -> the node pid (old behaviour)' ((Get-StopTarget $ownNode $null) -eq 10)
  Check 'stop: node board under cmd.exe -> the node pid' ((Get-StopTarget $ownNode (P 'cmd.exe' 5)) -eq 10)
  Check 'stop: foreign node -> nothing' ($null -eq (Get-StopTarget $foreignNode $null))
  Check 'stop: foreign node under the host -> nothing' ($null -eq (Get-StopTarget $foreignNode $hostProc))
  Check 'stop: host owns the port -> the host pid' ((Get-StopTarget $hostProc $null) -eq 20)
  Check 'stop: host name matched case-insensitively' ((Get-StopTarget (P 'PIXEL-AGENTS.EXE' 21 'x') $null) -eq 21)
  Check 'stop: own node child of the host -> the host pid' ((Get-StopTarget $ownNodeBare $hostProc) -eq 20)
  Check 'stop: unquoted cli path needs the host as parent' ($null -eq (Get-StopTarget $ownNodeBare $null))
  Check 'stop: other app on the port -> nothing' ($null -eq (Get-StopTarget (P 'nginx.exe' 30 'nginx.exe') $null))
}

if ($failures -gt 0) { Write-Host "$failures check(s) failed."; exit 1 }
Write-Host 'All checks passed.'
exit 0
