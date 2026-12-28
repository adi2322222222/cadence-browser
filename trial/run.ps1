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
"TEXT ours"
& "$place/hedgewren.com" do script https://github.com/ (Get-Content trial/look.js -Raw)
npm install --no-save --silent playwright-core
node trial/chrome.mjs
