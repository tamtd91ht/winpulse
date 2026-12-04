# Dau van tay cua ma nguon: "<so tep>:<lan sua moi nhat>". Launcher so no voi dau
# da ghi luc cai de biet ban dang cai co con khop voi source tren may khong.
#
# Chi tinh nhung tep anh huong toi ban build. Bo qua Cargo.lock vi chinh lan build
# co the ghi lai no.
#
# Giu file nay ASCII-only (xem ghi chu trong install-shortcuts.ps1).

function Get-SourceFiles([string]$repo) {
  $dirs  = 'src', 'src-tauri\src', 'src-tauri\icons', 'src-tauri\capabilities'
  $files = 'package.json', 'pnpm-lock.yaml', 'index.html', 'vite.config.ts', 'tsconfig.json',
           'src-tauri\Cargo.toml', 'src-tauri\build.rs', 'src-tauri\tauri.conf.json'
  foreach ($d in $dirs) {
    $p = Join-Path $repo $d
    if (Test-Path $p) { Get-ChildItem $p -Recurse -File }
  }
  foreach ($f in $files) {
    $p = Join-Path $repo $f
    if (Test-Path $p) { Get-Item $p }
  }
}

function Get-SourceNewest([string]$repo) {
  (Get-SourceFiles $repo | Measure-Object -Property LastWriteTimeUtc -Maximum).Maximum
}

function Get-SourceStamp([string]$repo) {
  $all = @(Get-SourceFiles $repo)
  $newest = ($all | Measure-Object -Property LastWriteTimeUtc -Maximum).Maximum
  '{0}:{1}' -f $all.Count, $newest.Ticks
}
