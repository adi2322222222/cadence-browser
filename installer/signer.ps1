# What the scripts for the key share.
$ErrorActionPreference = "Stop"

function Invoke-Tool([string]$Name) {
    & $Name @args
    if ($LASTEXITCODE -ne 0) { throw "$Name didn't work." }
}

$signer = "$PSScriptRoot/../tools/signer/Cargo.toml"
Invoke-Tool cargo build --quiet --release --locked --manifest-path $signer

# Hands the passphrase over in memory, because other programs can read what stands in a command.
function Invoke-Signer([string]$Passphrase) {
    $Passphrase | & cargo run --quiet --release --locked --manifest-path $signer "--" @args
    if ($LASTEXITCODE -ne 0) { throw "The signer didn't work." }
}

# The passphrase stands in a file that only this Windows account on this computer can read.
function Save-Passphrase([string]$Passphrase, [string]$Folder) {
    ConvertTo-SecureString $Passphrase -AsPlainText -Force | ConvertFrom-SecureString |
        Set-Content -Encoding Ascii "$Folder/passphrase.locked"
}

function Read-Passphrase([string]$Folder) {
    $locked = Get-Content "$Folder/passphrase.locked" | ConvertTo-SecureString
    (New-Object Management.Automation.PSCredential "key", $locked).GetNetworkCredential().Password
}
