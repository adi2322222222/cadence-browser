# Makes the key that signs new versions. Do this once, on your own computer.
param([string]$Folder = "$HOME\Hedgewren key")
$ErrorActionPreference = "Stop"
. "$PSScriptRoot/signer.ps1"

$public = "$PSScriptRoot/update-key.txt"
if (Test-Path $public) { throw "There is a key already. With a new one, no installed copy could be updated again." }
$passphrase = Read-Passphrase -New
if (-not $passphrase) { throw "No key was made." }
try {
    Invoke-Signer $passphrase key $Folder | Set-Content -Encoding Ascii $public
} catch {
    # An empty half would look like a key the next time.
    Remove-Item $public -ErrorAction SilentlyContinue
    Show-Message "No key was made. $_"
    throw
}
Show-Message ("Your key is ready. It is in $Folder. Copy that folder to a USB stick, and write the passphrase on " +
    "paper. If you lose either, no installed copy can ever be updated again.")
