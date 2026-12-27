# Checks the draft that GitHub built, signs it with your key, and gives it to everyone at once. Install
# the setup program from the draft and try it before you run this.
#
# With -Dev, it does the same for Hedgewren Dev, with the newest of its drafts.
param([switch]$Dev, [string]$Folder = "$HOME\Hedgewren key")
$repository = "adi2322222222/cadence-browser"
$branch = if ($Dev) { "dev" } else { "Cadence" }

. "$PSScriptRoot/signer.ps1"

$releases = Invoke-Tool gh api "repos/$repository/releases?per_page=100" | ConvertFrom-Json
$drafts = @($releases | Where-Object { $_.draft -and ($_.tag_name -like "*-dev.*") -eq $Dev })
if ($Dev) {
    # Every build of Dev leaves a draft. The newest has the highest number after "-dev.".
    $number = { [int]($args[0] -replace '.*-dev\.(\d+).*', '$1') }
    $drafts = @($drafts | Sort-Object { & $number $_.tag_name } | Select-Object -Last 1)
    # Once that one is out, the drafts that are left are older, and none of them may replace it.
    $out = $releases | Where-Object { $_.tag_name -eq "hedgewren-dev" }
    if ($drafts -and $out.body -match '-dev\.\d+' -and (& $number $drafts[0].tag_name) -le (& $number $Matches[0])) {
        throw "The newest draft, $($drafts[0].tag_name), is not newer than what is out."
    }
}
if ($drafts.Count -ne 1) { throw "There has to be exactly one draft of it on GitHub, but there are $($drafts.Count)." }
$tag = $drafts[0].tag_name

$work = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "hedgewren-publish-$([guid]::NewGuid())")
Push-Location $work
try {
    Invoke-Tool gh release download $tag --repo $repository --pattern hedgewren-setup.exe --pattern update.json
    $note = Get-Content -Raw update.json | ConvertFrom-Json
    if ("v$($note.version)" -ne $tag) { throw "The note is about $($note.version), but the draft is $tag." }
    if ($note.dev -ne $Dev) { throw "The note is about the other build." }
    if ((Get-FileHash hedgewren-setup.exe).Hash -ne $note.sha256) { throw "The setup program isn't the one in the note." }
    # Only the release workflow on the right branch may have made these files.
    foreach ($file in "hedgewren-setup.exe", "update.json") {
        Invoke-Tool gh attestation verify $file --repo $repository --source-ref "refs/heads/$branch" `
            --signer-workflow "$repository/.github/workflows/release.yml"
    }

    Invoke-Signer (Read-Passphrase $Folder) sign $Folder "$work/update.json" "$($drafts[0].name)"
    $made = Get-Content "$Folder/hedgewren.pub" | Select-Object -Last 1
    if ($made -ne (Get-Content -Raw "$PSScriptRoot/update-key.txt").Trim()) { throw "This isn't the key that installed copies trust." }
    if ($Dev) {
        # Installed copies of Hedgewren Dev look only at this one place. While its files change, they
        # don't fit together for some seconds, and a copy that asks then tries again later.
        if (-not ($releases | Where-Object { $_.tag_name -eq "hedgewren-dev" })) {
            Invoke-Tool gh release create hedgewren-dev --repo $repository --target $branch --prerelease --title "Hedgewren Dev" --notes "Not here yet."
        }
        Invoke-Tool gh release upload hedgewren-dev hedgewren-setup.exe update.json update.json.minisig2 --repo $repository --clobber
        $about = "The newest work on Hedgewren, to try it out. It installs next to Hedgewren and keeps its own bookmarks. This is version $($note.version)."
        Invoke-Tool gh release edit hedgewren-dev --repo $repository --prerelease --notes $about
        Invoke-Tool gh release delete $tag --repo $repository --yes
    } else {
        Invoke-Tool gh release upload $tag update.json.minisig2 --repo $repository
        Invoke-Tool gh release edit $tag --repo $repository --draft=false --latest
    }
    "$tag is out. Installed copies find it at their next start, or within a day."
} finally {
    Pop-Location
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
