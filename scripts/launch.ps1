# Loi tat WinPulse chay file nay (qua launch.vbs de khong hien cua so console).
# Neu source trong repo da doi so voi ban dang cai thi build + cai lai truoc, roi
# moi mo app. Khong con repo, hoac build loi, thi mo ban dang co.
#
# install-shortcuts.ps1 copy file nay vao thu muc cai va ghi duong dan repo vao
# source-path.txt ben canh.
#
# Giu file nay ASCII-only (xem ghi chu trong install-shortcuts.ps1).

$dir = $PSScriptRoot
$exe = Join-Path $dir 'winpulse.exe'

# Bam loi tat hai lan trong luc dang build thi khong build hai lan.
$mutex = New-Object System.Threading.Mutex($false, 'WinPulseLauncher')
if (-not $mutex.WaitOne(0)) { exit }

try {
  $repo = (Get-Content (Join-Path $dir 'source-path.txt') -ErrorAction Stop | Select-Object -First 1).Trim()
  $lib  = Join-Path $repo 'scripts\source-stamp.ps1'
  if (Test-Path $lib) {
    . $lib
    $have = Get-Content (Join-Path $dir 'source-stamp.txt') -ErrorAction SilentlyContinue | Select-Object -First 1
    if ((Get-SourceStamp $repo) -ne $have) {
      $update = Join-Path $repo 'scripts\update-desktop.ps1'
      Start-Process powershell -WindowStyle Normal -Wait -ArgumentList `
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$update`""
    }
  }
} catch {}

if (Test-Path $exe) { Start-Process $exe }
$mutex.ReleaseMutex()
