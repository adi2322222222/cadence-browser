# Installs Hedgewren like a person does, on a PC that has nothing but Windows: opens the setup
# program, presses Enter once, and expects the browser. Then it removes everything again.
param([Parameter(Mandatory)][string]$Setup, [string]$Name = "Hedgewren")
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$installed = "$env:LOCALAPPDATA\Programs\$Name\hedgewren.exe"
$icons = "Desktop", "Programs" | ForEach-Object { Join-Path ([Environment]::GetFolderPath($_)) "$Name.lnk" }

# The picture goes into the log as text, so that anyone who can read the log can see it.
function Show-Screen([string]$Name) {
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
    [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $bytes = [IO.MemoryStream]::new()
    $picture.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
    [Convert]::ToBase64String($bytes.ToArray()) -split "(.{4000})" -ne "" | ForEach-Object { "PICTURE $Name $_" } | Out-Host
}

function Wait-Window([string]$Program) {
    for ($wait = 0; $wait -lt 120; $wait++) {
        $window = Get-Process $Program -ErrorAction SilentlyContinue | Where-Object MainWindowTitle | Select-Object -First 1
        if ($window) { return $window }
        Start-Sleep -Milliseconds 500
    }
    throw "No window of $Program appeared."
}

# Build servers have Microsoft's C++ runtime, and a new PC doesn't.
$runtime = @(Get-Item "$env:SystemRoot\System32\vcruntime140*.dll", "$env:SystemRoot\System32\msvcp140*.dll")
foreach ($file in $runtime) {
    takeown /F $file.FullName | Out-Null
    icacls $file.FullName /grant "${env:USERNAME}:F" | Out-Null
    Rename-Item $file.FullName "$($file.Name).hidden"
}
# Other programs on a build server bring their own copy, which Windows would find through this.
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
"Hidden for this test: $($runtime.Name -join ', ')"
try {
    Start-Process $Setup
    $window = Wait-Window "hedgewren-setup*"
    Start-Sleep 2
    Show-Screen setup
    [void](New-Object -ComObject WScript.Shell).AppActivate($window.MainWindowTitle)
    [Windows.Forms.SendKeys]::SendWait("{ENTER}")
    try { $browser = Wait-Window hedgewren; Start-Sleep 3 } finally { Show-Screen installed }
    "ok: one key press installs the browser and opens it"

    foreach ($icon in $icons) { if (-not (Test-Path $icon)) { throw "There is no $icon." } }
    "ok: there is an icon on the desktop and in the Start menu"

    $relay = Join-Path (Split-Path $installed) hedgewren-relay.exe
    if (-not (Test-Path $relay)) { throw "There is no $relay." }
    "ok: the program for hidden windows is there"

    $page = Start-Process $installed "--check", "https://www.rust-lang.org/" -Wait -PassThru
    if ($page.ExitCode -ne 0) { throw "The installed browser can't open a page." }
    "ok: it opens a page without Microsoft's runtime in Windows"

    $test = Start-Process $installed "--break-in-test" -Wait -PassThru -RedirectStandardOutput break-in
    Get-Content break-in
    if ($test.ExitCode -ne 0) { throw "The break-in test failed." }
    "ok: no attack of the break-in test gets out of the installed browser"

    # A terminal finds the program with a console first, and waits for it.
    '{"asks":false}' | Set-Content "$env:LOCALAPPDATA\$Name\agent"
    $env:PATH = "$(Split-Path $installed);$env:PATH"
    $found = (Get-Command hedgewren).Source
    if ($found -notlike "*\hedgewren.com") { throw "A terminal finds '$found'." }
    $text = (hedgewren do read https://www.rust-lang.org/) -join "`n"
    if ($LASTEXITCODE -ne 0 -or $text -notlike "*Rust*") { throw "The command ended with ${LASTEXITCODE}: $text" }
    $picture = hedgewren do shot https://www.rust-lang.org/ --out "$env:TEMP\page.png"
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $picture)) { throw "There is no picture: $picture" }
    # Only a picture shows whether the text arrives on a real console.
    $terminal = Start-Process cmd "/k", "hedgewren do script https://www.rust-lang.org/ document.title" -PassThru
    Start-Sleep 12
    Show-Screen terminal
    taskkill /T /F /PID $terminal.Id | Out-Null
    "ok: commands work in a terminal"

    # What Hedgewren tells other programs about itself has to go together with it.
    $key = $Name.ToLower() -replace " ", "-"
    $guide = "$HOME\.claude\skills\$key\SKILL.md"
    $list = "$HOME\.cursor\mcp.json"
    foreach ($file in $guide, $list) { New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null }
    "old" | Set-Content $guide
    @{ mcpServers = @{ $key = @{ command = $installed; args = @("--agent") }; other = @{ command = "x" } } } |
        ConvertTo-Json -Depth 5 | Set-Content $list

    # An AI program keeps its end of the door running, also during an update.
    $start = [Diagnostics.ProcessStartInfo]::new($installed, "--agent")
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $start.RedirectStandardOutput = $true
    $agent = [Diagnostics.Process]::Start($start)
    function Open-WithAgent([string]$Address) {
        $agent.StandardInput.WriteLine((@{ jsonrpc = "2.0"; id = 1; method = "tools/call"; params = @{ name = "open_page"; arguments = @{ address = $Address } } } | ConvertTo-Json -Compress -Depth 5))
        $answer = $agent.StandardOutput.ReadLineAsync()
        if (-not $answer.Wait(60000)) { throw "The agent got no answer." }
        $answer.Result
    }
    $answer = Open-WithAgent "https://www.rust-lang.org/"
    Show-Screen agent
    if ($answer -notlike '*"isError":false*') { throw "The agent got: $answer" }
    $browser.Refresh()
    if ($browser.MainWindowTitle -notlike "*Rust*") { throw "The window shows '$($browser.MainWindowTitle)' and not the page of the agent." }
    "ok: an agent works in the window that is open"

    $aside = Join-Path (Split-Path $installed) earlier-1
    $update = Start-Process $Setup "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait -PassThru
    if ($update.ExitCode -eq 0 -or (Test-Path $aside)) { throw "An update changed the browser under an open window." }
    "ok: an update waits for the window"

    [void]$browser.CloseMainWindow()
    if (-not $browser.WaitForExit(20000)) { throw "The browser didn't close." }

    $update = Start-Process $Setup "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait -PassThru
    if ($update.ExitCode -ne 0) { throw "The update ended with $($update.ExitCode)." }
    if (-not (Test-Path $installed) -or -not (Test-Path "$aside\hedgewren.exe")) { throw "The update didn't move the version of the agent aside." }
    "ok: an update goes in while an AI program is open"

    # Soon after the person closed the window, the agent only learns that. If it goes on, a new one opens.
    $answer = Open-WithAgent "https://www.wikipedia.org/"
    if ($answer -like "*closed the browser*") { $answer = Open-WithAgent "https://www.wikipedia.org/" }
    Show-Screen agent-again
    if ($answer -notlike '*"isError":false*') { throw "The agent got: $answer" }
    $browser = Get-Process hedgewren | Where-Object MainWindowTitle | Select-Object -First 1
    if ($browser.Path -ne $installed) { throw "The agent opened '$($browser.Path)'." }
    $agent.StandardInput.Close()
    if (-not $agent.WaitForExit(20000)) { throw "The program of the agent didn't end." }
    if ($browser.HasExited) { throw "The window closed together with the program of the agent." }
    [void]$browser.CloseMainWindow()
    if (-not $browser.WaitForExit(20000)) { throw "The browser didn't close." }
    "ok: an agent opens the new version, and the window stays when the agent leaves"

    # Windows' virus scanner often reads the program for some seconds after it ended.
    $reader = [IO.File]::Open($installed, "Open", "Read", "ReadWrite, Delete")
    Start-Process (Join-Path (Split-Path $installed) unins000.exe) "/VERYSILENT", "/SUPPRESSMSGBOXES"
    Start-Sleep 3
    $reader.Dispose()
    # After an update, the icon on the desktop goes last, a moment after the program.
    for ($wait = 0; $wait -lt 30 -and (Test-Path (@($installed) + $icons)) -contains $true; $wait++) { Start-Sleep 1 }
    foreach ($left in @($installed) + $icons) { if (Test-Path $left) { throw "$left is still there after removing Hedgewren." } }
    "ok: removing it takes the program and both icons away"

    $servers = (Get-Content -Raw $list | ConvertFrom-Json).mcpServers
    if ((Test-Path $guide) -or $servers.$key -or -not $servers.other) { throw "AI programs still know it." }
    "ok: AI programs don't know it any more"
} finally {
    Get-Process hedgewren* -ErrorAction SilentlyContinue | Stop-Process -Force
    foreach ($file in $runtime) { Rename-Item "$($file.FullName).hidden" $file.Name }
}
