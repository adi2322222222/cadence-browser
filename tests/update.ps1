# The exit test of phase 3: an installed Hedgewren updates itself, but only to a newer version that
# is genuine. A server on this computer plays the one with the releases, and a key that is made
# here plays the real one.
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$work = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "hedgewren-update-$([guid]::NewGuid())")
$offered = New-Item -ItemType Directory "$work/offered"
$installed = "$env:LOCALAPPDATA\Programs\Hedgewren\hedgewren.exe"
$state = "$env:LOCALAPPDATA\Hedgewren\update"
$release = Resolve-Path target/release/examples/release.exe
$compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"

$env:HEDGEWREN_UPDATE_ADDRESS = "http://127.0.0.1:8123"
$env:HEDGEWREN_UPDATE_KEY = & $release test-key $work

function New-Setup([string]$Version) {
    $env:HEDGEWREN_VERSION = $Version
    cargo build --release --locked --workspace
    & $compiler /Q "/DVersion=$Version" "/DProgram=$(Resolve-Path target/release)" "/O$work\$Version" installer/hedgewren.iss
    Copy-Item target/release/hedgewren.exe "$work/$Version/"
    "Setup for {0}: {1:N0} MB" -f $Version, ((Get-Item "$work/$Version/hedgewren-setup.exe").Length / 1MB) | Out-Host
}

# Puts a release on the server that says it is `Version`.
function Publish([string]$Version, [string]$Setup) {
    Copy-Item "$work/$Setup/hedgewren-setup.exe" $offered
    & $release note $Version $offered
    & $release test-sign $work $offered
}

function Get-Questions { @(Select-String "update.json.minisig2" "$work/server.log").Count }

# Starts the installed browser, waits until it had time to ask, and closes it like a person does.
function Use-Browser {
    Remove-Item "$state/checked" -ErrorAction SilentlyContinue
    $asked = Get-Questions
    $browser = Start-Process $installed -PassThru -RedirectStandardError "$work/browser.log"
    Start-Sleep 30
    $browser.Refresh()
    if ($browser.HasExited) { throw "The browser stopped by itself with code $($browser.ExitCode)." }
    [void]$browser.CloseMainWindow()
    if (-not $browser.WaitForExit(20000)) { throw "The browser didn't close." }
    if ((Get-Questions) -eq $asked) { throw "The browser didn't ask for a new version." }
    # The setup program starts a helper with another name, so wait for both.
    for ($wait = 0; $wait -lt 90 -and (Get-Process hedgewren*); $wait++) { Start-Sleep 1 }
    Get-Content "$work/browser.log" | Where-Object { $_ -like "hedgewren:*" } | Out-Host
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

    Publish 0.0.9 0.2.0
    (Get-Content "$offered/update.json") -replace "0\.0\.9", "0.2.0" | Set-Content "$offered/update.json"
    Use-Browser
    Assert-Version 0.1.0 "a changed note is refused"

    Publish 0.2.0 0.2.0
    Use-Browser
    Assert-Version 0.2.0 "a genuine newer version is installed"
    Use-Browser
    Assert-Version 0.2.0 "the new version starts"

    $remove = Join-Path (Split-Path $installed) unins000.exe
    Start-Process $remove "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
    for ($wait = 0; $wait -lt 30 -and (Test-Path $installed); $wait++) { Start-Sleep 1 }
    if (Test-Path $installed) { throw "The program is still there after removing it." }
    "ok: Windows can remove it" | Out-Host
} finally {
    Stop-Process $server
    "What the server was asked for:" | Out-Host
    Get-Content "$work/server.log" | Out-Host
}
