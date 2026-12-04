# Cai "WinPulse" thanh app desktop: copy ban release vao
# %LOCALAPPDATA%\Programs\WinPulse, tao shortcut ngoai Desktop va trong
# Start Menu (tim bang nut Windows).
#
# Chay SAU KHI da build:
#
#   pnpm tauri build
#   pnpm desktop:install
#
# Go ra bang: pnpm desktop:uninstall
#
# Vi sao copy ra ngoai repo thay vi tro shortcut vao src-tauri\target: file exe
# dang chay bi Windows khoa, lan build sau se khong ghi de duoc; va "Khoi dong
# cung Windows" ghi duong dan exe vao registry nen can mot vi tri on dinh.
#
# Khong can quyen admin (chi ghi vao thu muc va registry cua tai khoan hien tai).
#
# Luu y: giu file nay ASCII-only - Windows PowerShell 5.1 doc file khong BOM theo
# ANSI codepage, tieng Viet co dau se thanh mojibake.

# Loi tat khong tro thang vao exe ma vao launch.vbs -> launch.ps1 trong thu muc
# cai: moi lan mo, launcher so source trong repo voi ban dang cai, khac thi build +
# cai lai (update-desktop.ps1) roi moi chay. -Stamp la dau van tay source ma
# update-desktop.ps1 da lay truoc khi build.

param([string]$Stamp = '')

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$built    = Join-Path $repoRoot 'src-tauri\target\release\winpulse.exe'

if (-not (Test-Path $built)) {
  Write-Host "KHONG thay $built"
  Write-Host "Hay chay 'pnpm tauri build' truoc, roi chay lai 'pnpm desktop:install'."
  exit 1
}

$name       = 'WinPulse'
$installDir = Join-Path $env:LOCALAPPDATA "Programs\$name"
$exe        = Join-Path $installDir 'winpulse.exe'

# Ban cu dang chay thi exe bi khoa: dung no truoc khi ghi de.
$running = Get-Process winpulse -ErrorAction SilentlyContinue |
  Where-Object { $_.Path -eq $exe }
if ($running) {
  $running | Stop-Process -Force
  Start-Sleep -Seconds 1
  Write-Host 'Da dung ban dang chay de cap nhat.'
}

# Ten cu cua app: don ban cai, shortcut va muc tu khoi dong cu de khong con hai ban.
$oldName = 'Desktop Optimize'
$oldDir  = Join-Path $env:LOCALAPPDATA "Programs\$oldName"
Get-Process desktop-optimize -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
if (Test-Path $oldDir) {
  Start-Sleep -Seconds 1
  Remove-Item $oldDir -Recurse -Force -ErrorAction SilentlyContinue
  if (Test-Path $oldDir) {
    Write-Host "KHONG xoa duoc ban cu ($oldDir) vi no dang chay o quyen quan tri. Hay thoat no roi chay lai."
    exit 1
  }
  Write-Host "Da go ban cu: $oldName"
}
foreach ($lnk in @(
  (Join-Path ([Environment]::GetFolderPath('Desktop')) "$oldName.lnk"),
  (Join-Path ([Environment]::GetFolderPath('StartMenu')) "Programs\$oldName.lnk")
)) {
  if (Test-Path $lnk) { Remove-Item $lnk -Force }
}
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
foreach ($value in @($oldName, 'desktop-optimize')) {
  if (Get-ItemProperty -Path $run -Name $value -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $run -Name $value
  }
}

New-Item -ItemType Directory -Force $installDir | Out-Null
try {
  Copy-Item $built $exe -Force
} catch {
  # Ban dang chay o quyen quan tri thi script nay khong dung duoc no.
  Write-Host "KHONG ghi de duoc $exe vi app dang chay."
  Write-Host "Hay thoat app (chuot phai bieu tuong o khay he thong > Thoat) roi chay lai 'pnpm desktop:install'."
  exit 1
}
Write-Host "Da cai: $exe"

# Launcher va duong dan repo de no biet source nam o dau.
Copy-Item (Join-Path $PSScriptRoot 'launch.ps1') $installDir -Force
Copy-Item (Join-Path $PSScriptRoot 'launch.vbs') $installDir -Force
Set-Content (Join-Path $installDir 'source-path.txt') $repoRoot -Encoding UTF8

# Cai tay (khong co -Stamp): chi coi ban nay la moi nhat khi exe duoc build sau lan
# sua source cuoi cung; khong thi bo dau de launcher tu build lai o lan mo toi.
. (Join-Path $PSScriptRoot 'source-stamp.ps1')
$stampFile = Join-Path $installDir 'source-stamp.txt'
if (-not $Stamp -and (Get-Item $built).LastWriteTimeUtc -ge (Get-SourceNewest $repoRoot)) {
  $Stamp = Get-SourceStamp $repoRoot
}
if ($Stamp) {
  Set-Content $stampFile $Stamp -Encoding ASCII
} elseif (Test-Path $stampFile) {
  Remove-Item $stampFile -Force
}

$links = @(
  (Join-Path ([Environment]::GetFolderPath('Desktop')) "$name.lnk"),
  (Join-Path ([Environment]::GetFolderPath('StartMenu')) "Programs\$name.lnk")
)

$ws = New-Object -ComObject WScript.Shell
foreach ($lnk in $links) {
  $sc = $ws.CreateShortcut($lnk)
  $sc.TargetPath = Join-Path $env:WINDIR 'System32\wscript.exe'
  $sc.Arguments  = '"' + (Join-Path $installDir 'launch.vbs') + '"'
  $sc.WorkingDirectory = $installDir
  $sc.WindowStyle = 1
  $sc.IconLocation = "$exe,0"
  $sc.Description = 'WinPulse - theo doi va toi uu CPU, RAM, GPU'
  $sc.Save()
  Write-Host "Da tao: $lnk"
}

Write-Host ''
Write-Host "Xong. Double-click '$name' ngoai Desktop, hoac nhan nut Windows go '$name'."
Write-Host '(Windows Search co the can vai chuc giay de index shortcut moi.)'
Write-Host 'Moi lan mo, app tu build lai neu source trong repo da thay doi.'
Write-Host 'Dong cua so thi app van chay nen o khay he thong; chuot phai bieu tuong de thoat.'
