# The exit test of phase 3: an installed Hedgewren updates itself, but only to a newer version that
# fits its note. A server on this computer plays the one with the releases.
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$work = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "hedgewren-update-$([guid]::NewGuid())")
$offered = New-Item -ItemType Directory "$work/offered"
$installed = "$env:LOCALAPPDATA\Programs\Hedgewren\hedgewren.exe"
$next = "$env:LOCALAPPDATA\Programs\Hedgewren\next"
$release = Resolve-Path target/release/examples/release.exe

$env:HEDGEWREN_UPDATE_ADDRESS = "http://127.0.0.1:8123"

function New-Setup([string]$Version) {
    $env:HEDGEWREN_VERSION = $Version
    cargo build --release --locked --workspace
    installer/build.ps1 -Version $Version -Out "$work/$Version"
    Copy-Item target/release/hedgewren.exe "$work/$Version/"
    "Setup for {0}: {1:N0} MB" -f $Version, ((Get-Item "$work/$Version/hedgewren-setup.exe").Length / 1MB) | Out-Host
}

# Puts a release on the server that says it is `Version`.
function Publish([string]$Version, [string]$Setup) {
    Copy-Item "$work/$Setup/hedgewren-setup.exe" $offered
    & $release note $Version $offered
}

function Get-Questions { @(Select-String "update.json" "$work/server.log").Count }

function Open-Browser {
    $browser = Start-Process $installed -PassThru -RedirectStandardError "$work/browser.log"
    for ($wait = 0; $wait -lt 60 -and -not $browser.MainWindowTitle; $wait++) { Start-Sleep -Milliseconds 500; $browser.Refresh() }
    if ($browser.HasExited) { throw "The browser stopped by itself with code $($browser.ExitCode)." }
    $browser
}

function Close-Browser($Browser) {
    $Browser.Refresh()
    [void]$Browser.CloseMainWindow()
    if (-not $Browser.WaitForExit(20000)) { throw "The browser didn't close." }
    Get-Content "$work/browser.log" | Where-Object { $_ -like "hedgewren:*" } | Out-Host
}

# Waits until a new version is unpacked next to the one that is open.
function Wait-Next {
    for ($wait = 0; $wait -lt 120 -and -not (Test-Path "$next/ready"); $wait++) { Start-Sleep -Milliseconds 500 }
    if (-not (Test-Path "$next/ready")) { throw "The new version never got ready." }
}

# Starts the installed browser, waits until it had time to ask, and closes it like a person does.
function Use-Browser {
    # Every start asks, however short ago the last time was.
    $asked = Get-Questions
    $browser = Open-Browser
    for ($wait = 0; $wait -lt 60 -and (Get-Questions) -eq $asked; $wait++) { Start-Sleep -Milliseconds 500 }
    if ((Get-Questions) -eq $asked) { throw "The browser didn't ask for a new version." }
    Start-Sleep 10
    Close-Browser $browser
    if (Test-Path "$next/ready") { throw "A version waits that nobody should want." }
}

function Assert-Version([string]$Version, [string]$Why) {
    $same = (Get-FileHash $installed).Hash -eq (Get-FileHash "$work/$Version/hedgewren.exe").Hash
    if (-not $same) { throw "$Why, but the installed program isn't $Version." }
    "ok: $Why" | Out-Host
}

New-Setup 0.1.0
New-Setup 0.2.0

$options = @{
    FilePath = "python"; PassThru = $true; RedirectStandardError = "$work/server.log"
    ArgumentList = "-m", "http.server", "8123", "--bind", "127.0.0.1", "--directory", "$offered"
}
$server = Start-Process @options
try {
    Start-Process "$work/0.1.0/hedgewren-setup.exe" "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
    Assert-Version 0.1.0 "the setup program installs Hedgewren"
    # Page processes have to start from the person's own folder too.
    $page = Start-Process $installed "--check", "https://www.rust-lang.org/" -Wait -PassThru
    if ($page.ExitCode -ne 0) { throw "The installed browser can't open a page." }
    "ok: the installed browser opens a page" | Out-Host

    Publish 0.0.9 0.2.0
    Use-Browser
    Assert-Version 0.1.0 "an older version is refused"

    Publish 0.2.0 0.2.0
    $setup = [IO.File]::OpenWrite("$offered/hedgewren-setup.exe")
    $setup.WriteByte(0)
    $setup.Close()
    Use-Browser
    Assert-Version 0.1.0 "a changed setup program is refused"

    Set-Content "$offered/update.json" "not json"
    Use-Browser
    Assert-Version 0.1.0 "an unreadable note is refused"

    Publish 0.2.0 0.2.0
    $time = [Diagnostics.Stopwatch]::StartNew()
    $browser = Open-Browser
    Wait-Next
    "A newer version is ready {0:N1} s after the start" -f $time.Elapsed.TotalSeconds | Out-Host
    Assert-Version 0.1.0 "nothing changes under an open window"
    $other = Open-Browser
    Close-Browser $browser
    Assert-Version 0.1.0 "nothing changes under a second window either"
    $time.Restart()
    Close-Browser $other
    "Closing the last window and putting the new version in took {0:N1} s" -f $time.Elapsed.TotalSeconds | Out-Host
    Assert-Version 0.2.0 "a newer version goes in when the last window closes"
    $page = Start-Process $installed "--check", "https://www.rust-lang.org/" -Wait -PassThru
    if ($page.ExitCode -ne 0) { throw "The new version can't open a page." }
    "ok: the new version opens a page" | Out-Host
    Use-Browser
    Assert-Version 0.2.0 "the new version starts"
    $left = Get-Item "$(Split-Path $installed)\earlier-*", $next -ErrorAction SilentlyContinue
    if ($left) { throw "These are still there: $left" }
    "ok: nothing is left of the old version" | Out-Host

    # Many people turn the computer off while the browser is open.
    Start-Process "$work/0.1.0/hedgewren-setup.exe" "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
    Assert-Version 0.1.0 "the older version is back for another test"
    $browser = Open-Browser
    Wait-Next
    Stop-Process $browser -Force
    $browser.WaitForExit()
    Start-Sleep 2
    Assert-Version 0.1.0 "a browser that is stopped puts nothing in"
    $time.Restart()
    $first = Start-Process $installed -PassThru -RedirectStandardError "$work/browser.log"
    if (-not $first.WaitForExit(20000)) { throw "The old version opened although a new one waits." }
    $browser = $null
    for ($wait = 0; $wait -lt 100 -and -not $browser; $wait++) {
        Start-Sleep -Milliseconds 200
        $browser = Get-Process hedgewren -ErrorAction SilentlyContinue | Where-Object MainWindowTitle | Select-Object -First 1
    }
    if (-not $browser) { throw "No window opened after the update." }
    "Putting it in at the next start, until there is a window, took {0:N1} s" -f $time.Elapsed.TotalSeconds | Out-Host
    Assert-Version 0.2.0 "the next start puts it in"
    Close-Browser $browser

    $remove = Join-Path (Split-Path $installed) unins000.exe
    Start-Process $remove "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
    for ($wait = 0; $wait -lt 30 -and (Test-Path $installed); $wait++) { Start-Sleep 1 }
    if (Test-Path $installed) { throw "The program is still there after removing it." }
    # The remover deletes itself a moment later.
    for ($wait = 0; $wait -lt 30 -and (Test-Path (Split-Path $installed)); $wait++) { Start-Sleep 1 }
    $left = Get-ChildItem -Recurse (Split-Path $installed) -ErrorAction SilentlyContinue
    if ($left) { throw "Removing it left these: $left" }
    "ok: Windows can remove it" | Out-Host
} finally {
    Stop-Process $server
    "What the server was asked for:" | Out-Host
    Get-Content "$work/server.log" | Out-Host
}
