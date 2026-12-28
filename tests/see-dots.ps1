# Presses buttons in the settings of the finished browser, and fails if the screen doesn't show dots
# that move there. Animations are first on and then off in Windows, as on some computers of people.
param([Parameter(Mandatory)][string]$Program)
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -ReferencedAssemblies System.Drawing.Common, System.Drawing.Primitives, System.Collections, System.Windows.Forms, System.Private.Windows.GdiPlus, System.Private.Windows.Core -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class Eye {
    [StructLayout(LayoutKind.Sequential)] public struct Place { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool draw);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Place place);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint what, int x, int y, uint wheel, UIntPtr more);
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool Ask(uint what, uint number, ref int answer, uint how);
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool Tell(uint what, uint number, IntPtr value, uint how);

    // What "Animation effects" in the settings of Windows changes.
    public static bool Animates() { int answer = 1; Ask(0x1042, 0, ref answer, 0); return answer != 0; }
    public static void SetAnimates(bool value) { Tell(0x1043, 0, value ? (IntPtr)1 : IntPtr.Zero, 2); }

    static bool IsSame(int[] one, int[] other) {
        for (int index = 0; index < one.Length; index++) if (one[index] != other[index]) return false;
        return true;
    }

    // Clicks where the pointer is, and returns every picture of `area` that is different from the one
    // before it.
    public static List<Bitmap> Click(Rectangle area) {
        var shots = new List<Bitmap>();
        var clock = Stopwatch.StartNew();
        bool isDown = false, isUp = false;
        while (clock.ElapsedMilliseconds < 900) {
            if (!isDown && clock.ElapsedMilliseconds > 60) { mouse_event(2, 0, 0, 0, UIntPtr.Zero); isDown = true; }
            if (!isUp && clock.ElapsedMilliseconds > 120) { mouse_event(4, 0, 0, 0, UIntPtr.Zero); isUp = true; }
            var shot = new Bitmap(area.Width, area.Height, PixelFormat.Format32bppRgb);
            using (var screen = Graphics.FromImage(shot)) screen.CopyFromScreen(area.Location, Point.Empty, area.Size);
            shots.Add(shot);
        }
        var different = new List<Bitmap>();
        int[] last = null;
        foreach (var shot in shots) {
            var all = new Rectangle(Point.Empty, area.Size);
            var data = shot.LockBits(all, ImageLockMode.ReadOnly, PixelFormat.Format32bppRgb);
            var pixels = new int[area.Width * area.Height];
            Marshal.Copy(data.Scan0, pixels, 0, pixels.Length);
            shot.UnlockBits(data);
            if (last != null && !IsSame(pixels, last)) different.Add(shot);
            last = pixels;
        }
        return different;
    }
}
'@

$before = [Eye]::Animates()
$failed = $false
foreach ($animates in $true, $false) {
    [Eye]::SetAnimates($animates)
    if ([Eye]::Animates() -ne $animates) { throw "Windows didn't change its animations." }
    # Nothing here belongs to a real person.
    $env:HEDGEWREN_FOLDER = Join-Path ([IO.Path]::GetFullPath($HOME)) "dots-$animates-$PID"
    $browser = Start-Process $Program -PassThru
    for ($wait = 0; $wait -lt 100 -and -not $browser.MainWindowTitle; $wait++) {
        Start-Sleep -Milliseconds 200
        $browser.Refresh()
    }
    Start-Sleep 4
    $window = $browser.MainWindowHandle
    [void][Eye]::MoveWindow($window, 0, 0, 1010, 740, $true)
    [void][Eye]::SetForegroundWindow($window)
    Start-Sleep 1
    [Windows.Forms.SendKeys]::SendWait("^,")
    Start-Sleep 2
    $corner = [Eye+Place]::new()
    [void][Eye]::ClientToScreen($window, [ref]$corner)
    # Three rows of the list with the pages of the settings.
    foreach ($y in 250, 285, 320) {
        $place = ($corner.X + 330), ($corner.Y + $y)
        [void][Eye]::SetCursorPos($place[0], $place[1])
        # The row turns over under the pointer first.
        Start-Sleep -Milliseconds 600
        $area = [Drawing.Rectangle]::new($place[0] - 40, $place[1] - 12, 80, 24)
        $shown = [Eye]::Click($area)
        "Animations of Windows: $animates, row at ${y}: $($shown.Count) pictures"
        # Without dots, there are two: one while the button is down, and one after it.
        if ($shown.Count -lt 5) { $failed = $true }
        Start-Sleep -Milliseconds 300
    }
    # The picture goes into the log as text, so that anyone who can read the log can see it.
    $screen = [Drawing.Bitmap]::new(1010, 740)
    [Drawing.Graphics]::FromImage($screen).CopyFromScreen(0, 0, 0, 0, $screen.Size)
    $bytes = [IO.MemoryStream]::new()
    $screen.Save($bytes, [Drawing.Imaging.ImageFormat]::Jpeg)
    [Convert]::ToBase64String($bytes.ToArray()) -split "(.{4000})" -ne "" | ForEach-Object { "PICTURE $animates $_" }
    [void]$browser.CloseMainWindow()
    if (-not $browser.WaitForExit(20000)) { $browser.Kill() }
}
[Eye]::SetAnimates($before)
if ($failed) { throw "Someone who presses a button doesn't see it." }
