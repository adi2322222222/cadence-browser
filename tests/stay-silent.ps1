# The exit test of phase 1: with only its start page open, the browser must send nothing.
#
# Windows itself records which program sends what. To show that the recording works, the script
# first opens a real website and expects to see that.
param([string]$Program = "target/release/hedgewren.exe", [double]$Minutes = 30)
$ErrorActionPreference = "Stop"

function Get-NetworkEvents([string[]]$Arguments, [double]$Seconds) {
    $file = Join-Path ([IO.Path]::GetTempPath()) "$([guid]::NewGuid()).etl"
    $all = "0xffffffffffffffff", "0xff"
    logman start hedgewren-network -p Microsoft-Windows-Kernel-Network @all -o $file -max 500 -ets | Out-Null
    logman update hedgewren-network -p Microsoft-Windows-DNS-Client @all -ets | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Windows didn't start the recording." }

    $options = @{ FilePath = (Resolve-Path $Program); PassThru = $true }
    if ($Arguments) { $options.ArgumentList = $Arguments }
    $browser = Start-Process @options
    Start-Sleep $Seconds
    if ($browser.HasExited) { throw "The browser stopped by itself with code $($browser.ExitCode)." }
    $ids = @(Get-Process hedgewren | ForEach-Object Id)
    Stop-Process -Name hedgewren
    logman stop hedgewren-network -ets | Out-Null

    # These events carry the id of the program that caused them. For network events it is the
    # first value, and for name lookups it is part of the event itself.
    Get-WinEvent -Path $file -Oldest | Where-Object {
        $id = if ($_.ProviderName -like "*Kernel-Network") { $_.Properties[0].Value } else { $_.ProcessId }
        $ids -contains $id
    }
}

$website = @(Get-NetworkEvents "https://www.rust-lang.org/" 20)
"Opening a website: $($website.Count) network events"
if ($website.Count -eq 0) { throw "The recording missed a website, so this test proves nothing." }

$idle = @(Get-NetworkEvents @() ($Minutes * 60))
"$Minutes minutes on the start page: $($idle.Count) network events"
$idle | Select-Object -First 40 | Format-Table TimeCreated, ProviderName, Id, Message -Wrap
if ($idle.Count -ne 0) { exit 1 }
