# Makes the key that signs new versions. Do this once, on your own computer.
param([string]$Folder = "$HOME\Hedgewren key")
. "$PSScriptRoot/signer.ps1"

$public = "$PSScriptRoot/update-key.txt"
if (Test-Path $public) { throw "There is a key already. With a new one, no installed copy could be updated again." }

$random = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($random)
$passphrase = [Convert]::ToBase64String($random)
$made = Invoke-Signer $passphrase key $Folder
Save-Passphrase $passphrase $Folder
# Better to find out now than at the first update whether everything fits together.
$try = New-TemporaryFile
Invoke-Signer (Read-Passphrase $Folder) sign $Folder $try "A try"
Remove-Item "$try*"
$made | Set-Content -Encoding Ascii $public
"The key is in $Folder. Make a copy with installer/copy-key.ps1, because without the key no installed copy can ever be updated again."
