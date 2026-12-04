# Build ban release tu source hien tai roi cai de len ban dang dung.
# Nut "Cap nhat" trong app goi file nay voi -Pull -Relaunch; cung chay tay duoc:
#
#   pnpm desktop:update
#
#   -Pull      keo commit moi ve truoc khi build
#   -Relaunch  mo lai app sau khi cai xong
#
# Giu file nay ASCII-only (xem ghi chu trong install-shortcuts.ps1).

param([switch]$Pull, [switch]$Relaunch)

$ErrorActionPreference = 'Stop'
$Host.UI.RawUI.WindowTitle = 'WinPulse - dang cap nhat'

$repoRoot = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'source-stamp.ps1')

function Fail([string]$why) {
  Write-Host ''
  Write-Host "CAP NHAT THAT BAI: $why"
  Write-Host 'Ban dang cai van giu nguyen. Nhan Enter de dong cua so nay.'
  [void](Read-Host)
  exit 1
}

Set-Location $repoRoot

if ($Pull) {
  Write-Host 'Dang keo source moi ve...'
  & git pull --ff-only
  if ($LASTEXITCODE -ne 0) {
    Write-Host 'KHONG keo duoc source moi (mat mang, hoac repo co thay doi chua commit bi dung).'
    Write-Host 'Van build tu source dang co tren may.'
  }
  Write-Host ''
}

# Lay dau van tay TRUOC khi build: sua source trong luc build thi app van bao co ban moi.
$stamp = Get-SourceStamp $repoRoot

Write-Host 'Dang build ban moi (vai phut)...'
Write-Host ''

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path $cargoBin) { $env:PATH = "$cargoBin;$env:PATH" }

# Tep tam cua lan build nam cung o dia voi repo, khong don vao o he thong.
$tmp = Join-Path $repoRoot 'src-tauri\target\tmp'
New-Item -ItemType Directory -Force $tmp | Out-Null
$env:TEMP = $tmp
$env:TMP  = $tmp

$lock    = Join-Path $repoRoot 'pnpm-lock.yaml'
$modules = Join-Path $repoRoot 'node_modules\.modules.yaml'
if (-not (Test-Path $modules) -or (Get-Item $lock).LastWriteTimeUtc -gt (Get-Item $modules).LastWriteTimeUtc) {
  & pnpm install
  if ($LASTEXITCODE -ne 0) { Fail 'pnpm install loi.' }
}

& pnpm desktop:build
if ($LASTEXITCODE -ne 0) { Fail 'build loi (xem thong bao phia tren).' }

& (Join-Path $PSScriptRoot 'install-shortcuts.ps1') -Stamp $stamp
if ($LASTEXITCODE -ne 0) { Fail 'khong cai de duoc ban moi.' }

if ($Relaunch) {
  Start-Process (Join-Path $env:LOCALAPPDATA 'Programs\WinPulse\winpulse.exe')
}
