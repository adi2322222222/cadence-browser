# Copies the key to another place, such as a USB stick, in case this computer breaks.
# Whoever has the copy can sign updates, so keep it where nobody else gets it.
param([Parameter(Mandatory)][string]$To, [string]$Folder = "$HOME\Hedgewren key")
. "$PSScriptRoot/signer.ps1"

$copy = New-Item -ItemType Directory -Force "$To/Hedgewren key"
Copy-Item "$Folder/hedgewren.key", "$Folder/hedgewren.pub" $copy
Read-Passphrase $Folder | Set-Content -Encoding Ascii "$copy/passphrase.txt"
# The copy has to work without this Windows account.
$try = New-TemporaryFile
Invoke-Signer (Get-Content "$copy/passphrase.txt") sign $copy $try "A try"
Remove-Item "$try*"
"A copy that works is in $copy."
