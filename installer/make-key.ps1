# Makes the key that signs new versions. Do this once, on your own computer.
param([string]$Folder = "$HOME\Hedgewren key")
$ErrorActionPreference = "Stop"

function Invoke-Tool([string]$Name) {
    & $Name @args
    if ($LASTEXITCODE -ne 0) { throw "$Name didn't work." }
}

$public = "$PSScriptRoot/update-key.txt"
if (Test-Path $public) { throw "There is a key already. With a new one, no installed copy could be updated again." }
if (-not (Get-Command rsign -ErrorAction SilentlyContinue)) {
    Invoke-Tool cargo install --locked rsign2@0.7.0
}
New-Item -ItemType Directory -Force $Folder | Out-Null

"Choose a long passphrase that you use nowhere else. You need it for every new version."
Invoke-Tool rsign generate -p "$Folder/hedgewren.pub" -s "$Folder/hedgewren.key"
Get-Content "$Folder/hedgewren.pub" | Select-Object -Last 1 | Set-Content -Encoding Ascii $public

""
"The key is in $Folder. Copy that folder to a USB stick, and write the passphrase on paper."
"If you lose either, no installed copy can ever be updated again."
