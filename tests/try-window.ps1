# Opens the finished browser on Windows, measures it and takes a picture of the screen.
param([string]$Address = "https://www.rust-lang.org/")
$ErrorActionPreference = "Stop"

$program = Get-Item target/release/hedgewren.exe
"Program size: {0:N0} MB" -f ($program.Length / 1MB)

$clock = [Diagnostics.Stopwatch]::StartNew()
$browser = Start-Process $program $Address -PassThru -RedirectStandardError window.log
# The window counts once it has a title. Before that, Windows may name a hidden helper window.
while (-not $browser.HasExited -and -not $browser.MainWindowTitle -and $clock.Elapsed.TotalSeconds -lt 60) {
    Start-Sleep -Milliseconds 10
    $browser.Refresh()
}
"Time until the window appears: {0:N0} ms" -f $clock.Elapsed.TotalMilliseconds
Start-Sleep 12

$total = 0
foreach ($process in Get-Process hedgewren) {
    $kind = if ($process.Id -eq $browser.Id) { "browser" } else { "page process" }
    "Memory of the {0}: {1:N0} MB" -f $kind, ($process.PrivateMemorySize64 / 1MB)
    $total += $process.PrivateMemorySize64
}
"Memory together: {0:N0} MB" -f ($total / 1MB)

# The picture goes into the log as text, so that anyone who can read the log can see it.
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
[Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
$bytes = [IO.MemoryStream]::new()
$picture.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
[Convert]::ToBase64String($bytes.ToArray()) -split "(.{4000})" -ne "" | ForEach-Object { "PICTURE $_" }

if ($browser.HasExited) {
    "The browser stopped by itself with code $($browser.ExitCode)."
} else {
    $clock.Restart()
    [void]$browser.CloseMainWindow()
    if ($browser.WaitForExit(20000)) {
        "Closed in {0:N0} ms with code {1}" -f $clock.Elapsed.TotalMilliseconds, $browser.ExitCode
    } else {
        "The browser didn't close within 20 seconds."
    }
}
Get-Content window.log -Tail 20
Get-Process hedgewren -ErrorAction SilentlyContinue | Stop-Process
if ($browser.ExitCode -ne 0) { exit 1 }
