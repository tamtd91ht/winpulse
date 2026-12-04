# Go "WinPulse": dung app, xoa shortcut, thu muc cai dat va muc
# "Khoi dong cung Windows". Cau hinh va nhat ky cua nguoi dung
# (%APPDATA%\com.winpulse.desktop) duoc GIU LAI.
#
# Luu y: giu file nay ASCII-only (xem install-shortcuts.ps1).

$ErrorActionPreference = 'Stop'

$name       = 'WinPulse'
$installDir = Join-Path $env:LOCALAPPDATA "Programs\$name"
$exe        = Join-Path $installDir 'winpulse.exe'

Get-Process winpulse -ErrorAction SilentlyContinue |
  Where-Object { $_.Path -eq $exe } | Stop-Process -Force
Start-Sleep -Seconds 1

$links = @(
  (Join-Path ([Environment]::GetFolderPath('Desktop')) "$name.lnk"),
  (Join-Path ([Environment]::GetFolderPath('StartMenu')) "Programs\$name.lnk")
)
foreach ($lnk in $links) {
  if (Test-Path $lnk) {
    Remove-Item $lnk -Force
    Write-Host "Da xoa: $lnk"
  }
}

if (Test-Path $installDir) {
  Remove-Item $installDir -Recurse -Force
  Write-Host "Da xoa: $installDir"
}

# Muc tu khoi dong do app tu ghi khi bat "Khoi dong cung Windows".
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
foreach ($value in @($name, 'winpulse', 'Desktop Optimize', 'desktop-optimize')) {
  if (Get-ItemProperty -Path $run -Name $value -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $run -Name $value
    Write-Host "Da xoa muc tu khoi dong: $value"
  }
}

# Muc "Nen bang WinPulse" tren menu chuot phai cua Explorer.
Get-ChildItem 'HKCU:\Software\Classes\SystemFileAssociations' -ErrorAction SilentlyContinue | ForEach-Object {
  $key = Join-Path $_.PSPath 'shell\WinPulse.Compress'
  if (Test-Path $key) {
    Remove-Item $key -Recurse -Force
    Write-Host "Da xoa muc menu chuot phai: $($_.PSChildName)"
  }
}

Write-Host ''
Write-Host 'Xong. Cau hinh cua ban van con trong %APPDATA%\com.winpulse.desktop.'
