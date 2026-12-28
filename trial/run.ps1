$ErrorActionPreference = "Continue"
gh release download hedgewren-dev -p hedgewren-setup.exe -p update.json
Get-Content update.json
Start-Process ./hedgewren-setup.exe "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
Start-Sleep 5
Get-Process hedgewren* -ErrorAction SilentlyContinue | Stop-Process -Force
$place = "$env:LOCALAPPDATA/Programs/Hedgewren Dev"
$env:HEDGEWREN_FOLDER = Join-Path ([IO.Path]::GetFullPath($HOME)) "look-$PID"
[void](New-Item -ItemType Directory -Force $env:HEDGEWREN_FOLDER)
'{"asks":false}' | Set-Content "$env:HEDGEWREN_FOLDER/agent" -NoNewline
Start-Process "$place/hedgewren.exe"
Start-Sleep 8
& "$place/hedgewren.com" do shot https://github.com/ --out ours.png
& "$place/hedgewren.com" do script https://github.com/ (Get-Content trial/look.js -Raw) > ours.txt
npm install --no-save --silent playwright-core
node trial/chrome.mjs
Add-Type -AssemblyName System.Drawing
foreach ($name in "ours", "chrome") {
    "TEXT $name"; Get-Content "$name.txt"
    if (-not (Test-Path "$name.png")) { continue }
    $all = [Drawing.Image]::FromFile((Resolve-Path "$name.png"))
    "$name is $($all.Width) x $($all.Height)"
    $bytes = [IO.MemoryStream]::new()
    $small = [Drawing.Bitmap]::new($all, [Math]::Min(1186, $all.Width), [int]($all.Height * [Math]::Min(1186, $all.Width) / $all.Width))
    $small.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
    [Convert]::ToBase64String($bytes.ToArray()) -split "(.{4000})" -ne "" | ForEach-Object { "PICTURE $name $_" }
}
