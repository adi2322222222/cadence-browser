# Uses the finished browser on Windows like a person does, with the mouse and the keyboard: copies,
# pastes, saves, chooses files in the windows that come from Windows, and fills the screen. The
# other tests can't reach those windows, or the clipboard that all programs share.
param([Parameter(Mandatory)][string]$Program)
$ErrorActionPreference = "Stop"

$port = 8123
# Not in the folder for temporary files: that one can have a short name, like RUNNER~1, which
# Explorer doesn't find again.
$folder = [IO.Path]::GetFullPath("$HOME/basics-$PID")
[void](New-Item -ItemType Directory $folder, "$folder/chosen")

#region Windows
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -Namespace Native -Name Window -MemberDefinition '
    [StructLayout(LayoutKind.Sequential)] public struct Place { public int X, Y, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool draw);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Place place);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Place place);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint what, int x, int y, uint wheel, UIntPtr more);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string kind, string title);'
$downloads = (New-Object -ComObject Shell.Application).Namespace("shell:Downloads").Self.Path

# The picture goes into the log as text, so that anyone who can read the log can see it.
function Show-Screen([string]$Name) {
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
    [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $bytes = [IO.MemoryStream]::new()
    $picture.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
    [Convert]::ToBase64String($bytes.ToArray()) -split "(.{4000})" -ne "" | ForEach-Object { "PICTURE $Name $_" } | Out-Host
}

function Get-Title { $browser.Refresh(); $browser.MainWindowTitle }
function Get-Size {
    $place = [Native.Window+Place]::new()
    [void][Native.Window]::GetClientRect($window, [ref]$place)
    $place.Right, $place.Bottom
}
function Set-Pointer([int]$X, [int]$Y) {
    $place = [Native.Window+Place]@{ X = $X; Y = $Y }
    [void][Native.Window]::ClientToScreen($window, [ref]$place)
    [void][Native.Window]::SetCursorPos($place.X, $place.Y)
    Start-Sleep -Milliseconds 300
}
function Click([int]$X, [int]$Y, [switch]$Right) {
    Set-Pointer $X $Y
    foreach ($what in $Right ? (8, 16) : (2, 4)) {
        [Native.Window]::mouse_event($what, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
    }
    Start-Sleep -Milliseconds 700
}
function Press([string]$Keys) {
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 500
}
# Puts the place of a file into the window from Windows that has this title. Typing it isn't safe:
# Windows completes names there, and loses letters meanwhile.
function Select-File([string]$Title, [string]$File) {
    Wait-Until "Windows asks '$Title'" { [Native.Window]::FindWindow("#32770", $Title) -ne [IntPtr]::Zero }
    Start-Sleep 2
    Show-Screen $Title.Split(" ")[0].ToLower()
    Set-Clipboard $File
    Press "^v"
    Press "{ENTER}"
}
# The window from Windows that shows this folder.
function Get-Folder([string]$Name) {
    (New-Object -ComObject Shell.Application).Windows() | Where-Object { $_.LocationName -eq $Name -and $_.Document }
}
function Get-CopiedPicture {
    $picture = [Windows.Forms.Clipboard]::GetImage()
    if ($picture) { "$($picture.Width)x$($picture.Height)" }
}
#endregion

function Wait-Until([string]$What, [scriptblock]$Test) {
    for ($wait = 0; $wait -lt 60; $wait++) {
        if (& $Test) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "This didn't happen: $What."
}
function Wait-File([string]$File) {
    Wait-Until "$File is there" { Test-Path $File }
    Start-Sleep -Milliseconds 500
}
# Opens a page of the website below. The page says in its title what happened to it.
function Open-Page([string]$Name) {
    Press "^l"
    Press "http://127.0.0.1:$port/$Name{ENTER}"
    Wait-Until "the page '$Name' opens" { (Get-Title) -eq $Name }
    Start-Sleep 1
}

# Every page is one big thing, so that it doesn't matter much where someone clicks.
$all = 'style="position:fixed;inset:0;width:100%;height:100%;font:40px sans-serif"'
$site = [hashtable]::Synchronized(@{
    "/copy" = "<title>copy</title><button $all onclick=`"navigator.clipboard.writeText('from the page: 1 € für 2').then(() => document.title = 'copied', why => document.title = why)`">Copy</button>"
    "/old-copy" = "<title>old-copy</title><textarea id=text>the old way</textarea><button $all onclick=`"text.select(); document.title = 'copied ' + document.execCommand('copy')`">Copy</button>"
    "/field" = "<title>field</title><textarea $all oninput=`"document.title = 'field has ' + this.value`"></textarea>"
    "/image" = "<title>image</title><img src=/bird.png $all>"
    "/link" = "<title>link</title><a href=/list.csv download $all>Download the list</a>"
    "/upload" = "<title>upload</title><input type=file accept=.txt $all onchange=`"fetch('/got', { method: 'POST', body: this.files[0] }).then(() => document.title = 'sent ' + this.files[0].name)`">"
    "/screen" = "<title>screen</title><button $all onclick=`"document.documentElement.requestFullscreen()`">Fill the screen</button>"
    "/list.csv" = "bird,month`nwren,May`n"
    Picture = [IO.File]::ReadAllBytes("$PSScriptRoot/../crates/shell/pictures/koi-day.png")
    Port = $port
})
$server = Start-ThreadJob -ArgumentList $site {
    param($site)
    $listener = [Net.HttpListener]::new()
    $listener.Prefixes.Add("http://127.0.0.1:$($site.Port)/")
    $listener.Start()
    while ($true) {
        $context = $listener.GetContext()
        $path = $context.Request.Url.AbsolutePath
        $answer = $context.Response
        if ($path -eq "/got") {
            $site.Got = [IO.StreamReader]::new($context.Request.InputStream).ReadToEnd()
            $body = [byte[]]@()
        } elseif ($path -eq "/bird.png") {
            $answer.ContentType = "image/png"
            $body = $site.Picture
        } elseif ($site.ContainsKey($path)) {
            $answer.ContentType = $path -like "*.csv" ? "text/csv" : "text/html; charset=utf-8"
            $body = [Text.Encoding]::UTF8.GetBytes($site[$path])
        } else {
            $answer.StatusCode = 404
            $body = [byte[]]@()
        }
        $answer.OutputStream.Write($body, 0, $body.Length)
        $answer.Close()
        if ($path -eq "/end") { return }
    }
}

$env:HEDGEWREN_FOLDER = "$folder/remembered"
$browser = Start-Process $Program "http://127.0.0.1:$port/copy" -PassThru -RedirectStandardError "$folder/log"
try {
    Wait-Until "the window opens" { (Get-Title) -eq "copy" }
    $window = $browser.MainWindowHandle
    [void][Native.Window]::MoveWindow($window, 0, 0, 1000, 700, $true)
    Start-Sleep 2
    $width, $height = Get-Size
    # A place on the page, below everything that the browser may show above it.
    $x = 600
    $y = 300

    Click $x $y
    Wait-Until "the page says that it copied" { (Get-Title) -eq "copied" }
    if ((Get-Clipboard -Raw) -ne "from the page: 1 € für 2") { throw "The clipboard has '$(Get-Clipboard -Raw)'." }
    "ok: the copy button of a website works"

    Open-Page old-copy
    Click $x $y
    Wait-Until "the page says that it copied" { (Get-Title) -eq "copied true" }
    if ((Get-Clipboard -Raw) -ne "the old way") { throw "The clipboard has '$(Get-Clipboard -Raw)'." }
    "ok: the old kind of copy button works too"

    Open-Page field
    Set-Clipboard "from Windows"
    Click $x $y
    Press "^v"
    Wait-Until "the page gets the text" { (Get-Title) -eq "field has from Windows" }
    Press "{END}, and back"
    Press "^a"
    Press "^c"
    if ((Get-Clipboard -Raw) -ne "from Windows, and back") { throw "The clipboard has '$(Get-Clipboard -Raw)'." }
    "ok: text goes from Windows into a page and back"

    Open-Page image
    Click $x $y -Right
    Show-Screen menu
    Click ($x + 60) ($y + 88)
    Wait-Until "the picture is in the clipboard" { (Get-CopiedPicture) -eq "640x400" }
    "ok: right-click copies an image"

    Click $x $y -Right
    Click ($x + 60) ($y + 56)
    Wait-File "$downloads/bird.png"
    if ((Get-Item "$downloads/bird.png").Length -ne $site.Picture.Length) { throw "The saved image has another size." }
    "ok: right-click saves an image"

    Open-Page link
    Press "^s"
    Wait-File "$downloads/link.html"
    "ok: Ctrl+S saves the page"

    Click $x $y
    Show-Screen offer
    Click ($width - 158) 88
    Select-File "Save the file" ([IO.Path]::GetFullPath("$folder/chosen/mine.csv"))
    Wait-File "$folder/chosen/mine.csv"
    if ((Get-Content -Raw "$folder/chosen/mine.csv") -ne $site["/list.csv"]) { throw "The file has something else in it." }
    if ($IsWindows -and (Get-Content "$folder/chosen/mine.csv" -Stream Zone.Identifier) -notcontains "ZoneId=3") { throw "Windows doesn't know that the file is from the internet." }
    "ok: 'Save as…' puts a file where the person says"

    Press "^j"
    Start-Sleep 1
    Show-Screen downloads
    Press "{ESC}"

    "chosen by a person" | Set-Content -NoNewline "$folder/chosen/notes.txt"
    Open-Page upload
    Click $x $y
    Select-File "Choose a file for 127.0.0.1" ([IO.Path]::GetFullPath("$folder/chosen/notes.txt"))
    Wait-Until "the page gets the file" { (Get-Title) -eq "sent notes.txt" }
    if ($site.Got -ne "chosen by a person") { throw "The website got '$($site.Got)'." }
    "ok: a page gets the file that the person chose"

    Open-Page screen
    Click $x $y
    Wait-Until "the page fills the screen" { (Get-Size)[1] -gt $height }
    Show-Screen full
    Press "{ESC}"
    Wait-Until "the window is as before" { (Get-Size)[1] -eq $height }
    Press "{F11}"
    Wait-Until "F11 fills the screen" { (Get-Size)[1] -gt $height }
    Press "{F11}"
    Wait-Until "F11 brings the window back" { (Get-Size)[1] -eq $height }
    "ok: a page and F11 fill the screen, and the window comes back"

    Press "^j"
    Start-Sleep 1
    # Explorer often forgets to select the file when it opens a folder for the first time.
    Click ($width - 122) 270
    Wait-Until "Windows opens the folder" { Get-Folder chosen }
    Start-Sleep 2
    (Get-Folder chosen).Quit()
    Start-Sleep 1
    Click ($width - 122) 270
    Wait-Until "Windows shows the file there" { Get-Folder chosen | ForEach-Object { $_.Document.SelectedItems() } | Where-Object Path -eq ([IO.Path]::GetFullPath("$folder/chosen/mine.csv")) }
    Show-Screen folder
    (Get-Folder chosen).Quit()
    "ok: 'Show in folder' leads to the file"
} catch {
    Show-Screen failed
    "The title of the window is '$(Get-Title)'. Folders: $(Get-Folder chosen | ForEach-Object { "$($_.LocationURL) with $(@($_.Document.SelectedItems() | ForEach-Object Name)) selected" })"
    throw
} finally {
    Get-Content "$folder/log" -Tail 20
    $browser | Stop-Process -ErrorAction SilentlyContinue
    # A window that stays would cover what comes after this test.
    Get-Folder chosen | ForEach-Object { $_.Quit() }
    [void](Invoke-WebRequest "http://127.0.0.1:$port/end" -SkipHttpErrorCheck -TimeoutSec 5)
}
