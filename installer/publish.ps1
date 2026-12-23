# Checks the draft that GitHub built, signs it with your key, and gives it to everyone.
param([string]$Folder = "$HOME\Hedgewren key")
$ErrorActionPreference = "Stop"
$repository = "adi2322222222/cadence-browser"

function Invoke-Tool([string]$Name) {
    & $Name @args
    if ($LASTEXITCODE -ne 0) { throw "$Name didn't work. Nothing is published." }
}

$releases = Invoke-Tool gh api "repos/$repository/releases?per_page=100" | ConvertFrom-Json
$drafts = @($releases | Where-Object { $_.draft })
if ($drafts.Count -ne 1) { throw "There has to be exactly one draft on GitHub, but there are $($drafts.Count)." }
$tag = $drafts[0].tag_name

$work = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "hedgewren-publish-$([guid]::NewGuid())")
Push-Location $work
try {
    Invoke-Tool gh release download $tag --repo $repository --pattern hedgewren-setup.exe --pattern update.json
    $note = Get-Content -Raw update.json | ConvertFrom-Json
    if ("v$($note.version)" -ne $tag) { throw "The note is about $($note.version), but the draft is $tag." }
    if ((Get-FileHash hedgewren-setup.exe).Hash -ne $note.sha256) { throw "The setup program isn't the one in the note." }
    # Only the release workflow on the main branch may have made these files.
    foreach ($file in "hedgewren-setup.exe", "update.json") {
        Invoke-Tool gh attestation verify $file --repo $repository --source-ref refs/heads/Cadence `
            --signer-workflow "$repository/.github/workflows/release.yml"
    }

    "The setup of $tag opens now. Install it and use it for a while."
    Start-Process ./hedgewren-setup.exe
    if ((Read-Host "Does it work? Type yes to give it to everyone") -ne "yes") { throw "Nothing is published." }

    # Without a comment of ours, the signature would say in which folder of your computer the file was.
    Invoke-Tool rsign sign -s "$Folder/hedgewren.key" -x update.json.minisig2 -t "Hedgewren $tag" update.json
    $key = (Get-Content -Raw "$PSScriptRoot/update-key.txt").Trim()
    Invoke-Tool rsign verify -P $key -x update.json.minisig2 update.json
    Invoke-Tool gh release upload $tag update.json.minisig2 --repo $repository
    Invoke-Tool gh release edit $tag --repo $repository --draft=false --latest
    "$tag is out. Installed copies find it within a day."
} finally {
    Pop-Location
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
