<#
  Chạy Agent Board như một tiến trình riêng của Windows, không thuộc terminal/herdr/omp nào.
  Lý do: chạy bằng service của omp thì khi herdr hoặc các session omp bị đóng (SIGHUP), board chết theo.
  Ở đây board được tạo qua WMI (Win32_Process.Create) nên không nằm trong cây tiến trình hay job của ai.

  Cách dùng (từ thư mục repo, sau `npm run build`):
    powershell -ExecutionPolicy Bypass -File scripts\board-start.ps1            # bật (bỏ qua nếu đang chạy)
    powershell -ExecutionPolicy Bypass -File scripts\board-start.ps1 -Restart   # tắt rồi bật lại (sau khi build bản mới)
    powershell -ExecutionPolicy Bypass -File scripts\board-start.ps1 -Stop      # tắt
    ... -RotateToken   # thay token mới trước khi bật: mọi link cũ (mọi máy) hết quyền
    ... -Open          # mở board trong trình duyệt, token đọc thẳng từ file, không in ra màn hình/log
    ... -Engine host   # chạy qua host Rust (pixel-agents.exe) thay vì node trực tiếp; mặc định -Engine node
    ... -Engine rust   # board chạy hẳn bằng Rust (pixel-agents.exe --engine rust), không có tiến trình Node của board
    ... -HostExe <đường dẫn>  # exe của host; mặc định env PIXEL_AGENTS_HOST_EXE, rồi V:\cargo-target\pixel-agents\release\pixel-agents.exe
    ... -DryRun        # chỉ in dòng lệnh sẽ chạy rồi thoát: không bật, không tắt gì
  Log: %LOCALAPPDATA%\omp-control-room\board.log (token được giấu, không có trong log).
  Với -Engine host chính host ghi board.log (đã giấu token), script không chuyển hướng thêm.
  Tắt/khởi động lại nhận ra board theo tên exe nên đổi engine bằng -Restart -Engine <mới> chạy được.
#>
param(
  [int]$Port = 3197,
  [switch]$Restart,
  [switch]$Stop,
  [switch]$RotateToken,
  [switch]$Open,
  [ValidateSet('node', 'host', 'rust')][string]$Engine = 'node',
  [string]$HostExe,
  [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$logDir = Join-Path $env:LOCALAPPDATA 'omp-control-room'
$cli = Join-Path $repo 'dist\cli.js'
$log = Join-Path $logDir 'board.log'
if (-not $HostExe) { $HostExe = $env:PIXEL_AGENTS_HOST_EXE }
if (-not $HostExe) { $HostExe = 'V:\cargo-target\pixel-agents\release\pixel-agents.exe' }
$hostName = [IO.Path]::GetFileName($HostExe)

function ListenerPid {
  $conn = Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort $Port -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($conn) { return [int]$conn.OwningProcess }
  return $null
}

# Decides which process to stop for the one that owns the port, matching by exe name and
# never touching an unrelated app: the node.exe running THIS repo's CLI (node engine), the
# host exe itself (host engine once it serves the port), or the host exe that is the parent
# of the node child it supervises (the child dies with it through its Job Object).
# Returns the pid to stop, or $null when the owner is not our board.
function Get-StopTarget($owner, $parent) {
  if ($owner.Name -ieq $hostName) { return [int]$owner.ProcessId }
  if ($owner.Name -ne 'node.exe' -or -not $owner.CommandLine) { return $null }
  if ($owner.CommandLine.IndexOf("`"$cli`"", [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    if ($parent -and $parent.Name -ieq $hostName) { return [int]$parent.ProcessId }
    return [int]$owner.ProcessId
  }
  # The host starts node without quoting a path that has no spaces.
  if ($parent -and $parent.Name -ieq $hostName -and
    $owner.CommandLine.IndexOf($cli, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    return [int]$parent.ProcessId
  }
  return $null
}

function StopBoard {
  $owner = ListenerPid
  if (-not $owner) { Write-Host "Không có board nào ở cổng $Port."; return }
  # Only stop our own board: the port may belong to another app, even another Node CLI.
  $proc = Get-CimInstance Win32_Process -Filter "ProcessId = $owner"
  $parent = if ($proc.ParentProcessId) {
    Get-CimInstance Win32_Process -Filter "ProcessId = $($proc.ParentProcessId)" -ErrorAction SilentlyContinue
  }
  $target = Get-StopTarget $proc $parent
  if (-not $target) {
    throw "Cổng $Port đang thuộc tiến trình khác ($($proc.Name), pid $owner), không phải board của $repo; không tắt."
  }
  Stop-Process -Id $target -Force
  for ($i = 0; $i -lt 20 -and (ListenerPid); $i++) { Start-Sleep -Milliseconds 250 }
  # Safety net: a node child that outlived its host would keep the port.
  if ((ListenerPid) -eq $owner -and $target -ne $owner) { Stop-Process -Id $owner -Force }
  Write-Host "Đã tắt board (pid $target)."
}

# The command line handed to Win32_Process.Create. WMI does not pass this script's
# environment on, so the host engine goes through cmd.exe to set the host's inputs.
function Get-BoardCommand([string]$node) {
  $rotate = if ($RotateToken) { ' --rotate-token' } else { '' }
  $hostEnv = "set `"PIXEL_AGENTS_NODE=$node`" && set `"PIXEL_AGENTS_CLI_JS=$cli`""
  if ($Engine -eq 'rust') {
    # The Rust engine writes no board.log of its own; --hide-token keeps the token out of it.
    return "cmd.exe /d /c `"$hostEnv && `"$hostExe`" --engine rust --port $Port --hide-token$rotate >> `"$log`" 2>&1`""
  }
  if ($Engine -eq 'host') {
    # The host writes board.log itself (token redacted): no redirect here, or every line is logged twice.
    return "cmd.exe /d /c `"$hostEnv && `"$hostExe`" --port $Port --hide-token$rotate`""
  }
  return "cmd.exe /d /c `"`"$node`" `"$cli`" --port $Port --hide-token$rotate >> `"$log`" 2>&1`""
}

function OpenBoard {
  if (-not $Open) { return }
  # The privileged URL carries the persisted token; build it here and hand it to the
  # browser only, so it never reaches the console, the log or a shell history.
  $tokenFile = Join-Path $env:USERPROFILE '.pixel-agents\standalone-token'
  if (-not (Test-Path $tokenFile)) { throw "Chưa có file token $tokenFile." }
  $token = (Get-Content -Raw -Path $tokenFile).Trim()
  Start-Process "http://127.0.0.1:$Port/?token=$([Uri]::EscapeDataString($token))"
  Write-Host 'Đã mở board trong trình duyệt.'
}

if ($DryRun) {
  $dryNode = (Get-Command node -ErrorAction SilentlyContinue).Source
  if (-not $dryNode) { $dryNode = 'node' }
  Write-Output "Engine: $Engine"
  Write-Output "MatchName: $hostName"
  Write-Output "CommandLine: $(Get-BoardCommand $dryNode)"
  Write-Output "CurrentDirectory: $repo"
  exit 0
}
if ($Stop) { StopBoard; exit 0 }
# A running board keeps the token it started with, so a rotation needs a restart.
if ($Restart -or $RotateToken) { StopBoard }
elseif (ListenerPid) { Write-Host "Board đã chạy ở cổng $Port (pid $(ListenerPid))."; OpenBoard; exit 0 }

if (-not (Test-Path $cli)) { throw "Chưa có $cli. Chạy npm run build trước." }
if ($Engine -ne 'node' -and -not (Test-Path $hostExe)) {
  throw "Chưa có $hostExe. Build host: cargo build --release -p pa-cli (CARGO_TARGET_DIR=V:/cargo-target/pixel-agents), hoặc đặt -HostExe / env PIXEL_AGENTS_HOST_EXE."
}
$node = (Get-Command node -ErrorAction Stop).Source
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$engineNote = if ($Engine -ne 'node') { " ($Engine)" } else { '' }
Add-Content -Path $log -Value "`n==== $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') bật board cổng $Port$engineNote ===="

$command = Get-BoardCommand $node
$startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0 }
$result = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
  CommandLine = $command
  CurrentDirectory = $repo
  ProcessStartupInformation = $startup
}
if ($result.ReturnValue -ne 0) { throw "Windows không tạo được tiến trình (mã $($result.ReturnValue))." }

for ($i = 0; $i -lt 120 -and -not (ListenerPid); $i++) { Start-Sleep -Milliseconds 500 }
if (-not (ListenerPid)) { throw "Board chưa nghe cổng $Port sau 60 giây. Xem log: $log" }
Write-Host "Board đang chạy ở http://127.0.0.1:$Port (pid $(ListenerPid)). Log: $log" -ForegroundColor Green

OpenBoard
