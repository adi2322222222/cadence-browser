param([string]$Shell)
$ErrorActionPreference = "Stop"
$real = (Get-Command rsign.exe).Source
function rsign { if ($args[0] -eq "verify") { & $real @args } else { $rest = $args[1..($args.Count-1)]; & $real $args[0] -W @rest } }
$global:calls = @()
New-Item -ItemType Directory -Force "$PWD/fake" | Out-Null
$fake = "$PWD/fake"
Set-Content "$fake/hedgewren-setup.exe" "x"; Copy-Item C:\Windows\System32\where.exe "$fake/hedgewren-setup.exe" -Force
$hash = (Get-FileHash "$fake/hedgewren-setup.exe").Hash.ToLower()
"{""version"":""0.0.1"",""size"":1,""sha256"":""$hash""}" | Set-Content -Encoding Ascii "$fake/update.json"
function gh {
    $global:calls += ,($args -join " ")
    $global:LASTEXITCODE = 0
    if ($args[0] -eq "api") { '[{"tag_name":"v0.0.1","draft":true},{"tag_name":"v0.0.0","draft":false}]' }
    if ("$($args[0]) $($args[1])" -eq "release download") { Copy-Item "$fake/*" . }
    if ("$($args[0]) $($args[1])" -eq "release upload") { Get-Content update.json.minisig2 | ForEach-Object { $_.Substring(0, [Math]::Min(90, $_.Length)) } | Out-Host }
}
function Read-Host { "yes" }
$PSVersionTable.PSVersion.ToString()
installer/make-key.ps1 -Folder "$PWD/a key"
Get-ChildItem "$PWD/a key"; (Get-Content installer/update-key.txt).Length
installer/publish.ps1 -Folder "$PWD/a key"
"--- calls"; $global:calls
try { installer/make-key.ps1 -Folder "$PWD/a key"; "NOT REFUSED" } catch { "refused: $_" }
Add-Content "$fake/hedgewren-setup.exe" "y"
try { installer/publish.ps1 -Folder "$PWD/a key"; "NOT REFUSED" } catch { "refused: $_" }
Remove-Item installer/update-key.txt; Remove-Item -Recurse "a key","fake"
