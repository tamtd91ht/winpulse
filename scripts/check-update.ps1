# App goi file nay (an, khong hien cua so) de biet co ban moi hay khong. In ra mot
# dong JSON:
#
#   behind  - so commit tren remote ma repo chua co
#   local   - source trong repo khac voi ban dang cai (vua pull, hoac sua tay)
#   offline - khong fetch duoc; behind khi do la theo lan fetch truoc
#
# Giu file nay ASCII-only (xem ghi chu trong install-shortcuts.ps1).

param([string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\WinPulse'))

$ErrorActionPreference = 'SilentlyContinue'

$repoRoot = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'source-stamp.ps1')

$behind  = 0
$offline = $true
if (Get-Command git) {
  & git -C $repoRoot fetch --quiet 2>$null
  $offline = $LASTEXITCODE -ne 0
  $n = & git -C $repoRoot rev-list --count 'HEAD..@{u}' 2>$null
  if ($LASTEXITCODE -eq 0) { $behind = [int]$n }
}

$have  = Get-Content (Join-Path $InstallDir 'source-stamp.txt') | Select-Object -First 1
$local = (Get-SourceStamp $repoRoot) -ne $have

'{{"behind":{0},"local":{1},"offline":{2}}}' -f $behind, "$local".ToLower(), "$offline".ToLower()
