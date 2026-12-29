param([int]$Part, [int]$Parts)
$ErrorActionPreference = "Continue"
$place = (Resolve-Path program).Path
[void](New-Item -ItemType Directory -Force out)
$env:RUST_LOG = "error,hedgewren_media=debug"
Start-Process "$place/zz_sites.exe" "out", "trial/sites.txt", $Part, $Parts -Wait -NoNewWindow -RedirectStandardOutput sites.log -RedirectStandardError sites.err
Get-Content sites.log
Get-Content sites.err -Tail 120
Add-Type -AssemblyName System.Drawing
Get-ChildItem out/*.png | ForEach-Object {
    $all = [Drawing.Image]::FromFile($_.FullName)
    $small = [Drawing.Bitmap]::new($all, 800, 500)
    $bytes = [IO.MemoryStream]::new(); $small.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
    $name = $_.BaseName
    [Convert]::ToBase64String($bytes.ToArray()) -split "(.{8000})" -ne "" | ForEach-Object { "PICTURE $name $_" }
}
$env:RUST_LOG = ''
node trial/dump.mjs $(if ($Part -eq 0) { 0 } elseif ($Part -eq 1) { 1 } elseif ($Part -eq 3) { 11 })
if ($Part -eq 0) {
    $env:HEDGEWREN_FOLDER = Join-Path ([IO.Path]::GetFullPath($HOME)) "look-$PID"
    [void](New-Item -ItemType Directory -Force $env:HEDGEWREN_FOLDER)
    '{"asks":false}' | Set-Content "$env:HEDGEWREN_FOLDER/agent" -NoNewline
    $browser = Start-Process "$place/hedgewren.exe" -PassThru
    Start-Sleep 8
    node trial/shell.mjs "$place/hedgewren.exe"
    Stop-Process $browser
}
exit 0
