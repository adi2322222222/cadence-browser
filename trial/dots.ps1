# Presses buttons in the settings of an installed Hedgewren Dev and records what the screen shows.
param([string]$Program)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -ReferencedAssemblies System.Drawing.Common, System.Drawing.Primitives, System.Collections, System.Windows.Forms, System.Private.Windows.GdiPlus, System.Private.Windows.Core -TypeDefinition @'
using System; using System.Collections.Generic; using System.Diagnostics; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices;
public static class Eye {
  [StructLayout(LayoutKind.Sequential)] public struct Place { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool draw);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Place p);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint what, int x, int y, uint wheel, UIntPtr more);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfoW(uint what, uint a, ref int value, uint b);
  [DllImport("user32.dll", EntryPoint="SystemParametersInfoW")] public static extern bool Set(uint what, uint a, IntPtr value, uint b);
  public static bool Moves() { int v = 7; SystemParametersInfoW(0x1042, 0, ref v, 0); return v != 0; }
  public static string Press(int x, int y, Rectangle area, string name, int milliseconds) {
    
    var shots = new List<Bitmap>(); var times = new List<long>(); var clock = Stopwatch.StartNew(); int step = 0;
    while (clock.ElapsedMilliseconds < milliseconds) {
      if (step == 0 && clock.ElapsedMilliseconds > 60) { mouse_event(2, 0, 0, 0, UIntPtr.Zero); step = 1; }
      if (step == 1 && clock.ElapsedMilliseconds > 120) { mouse_event(4, 0, 0, 0, UIntPtr.Zero); step = 2; }
      var shot = new Bitmap(area.Width, area.Height, PixelFormat.Format32bppRgb);
      times.Add(clock.ElapsedMilliseconds);
      using (var g = Graphics.FromImage(shot)) g.CopyFromScreen(area.Location, Point.Empty, area.Size);
      shots.Add(shot);
    }
    int different = 0; ulong last = 0; var when = "";
    for (int i = 0; i < shots.Count; i++) {
      var data = shots[i].LockBits(new Rectangle(Point.Empty, area.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppRgb);
      var bytes = new int[area.Width * area.Height]; Marshal.Copy(data.Scan0, bytes, 0, bytes.Length); shots[i].UnlockBits(data);
      ulong hash = 14695981039346656037; foreach (var b in bytes) hash = (hash ^ (uint)b) * 1099511628211;
      if (i > 0 && hash != last) { different++; when += " " + times[i]; shots[i].Save(name + "-" + different.ToString("00") + ".png"); }
      last = hash;
    }
    return name + ": " + shots.Count + " pictures, " + different + " changes at" + when;
  }
}
'@
$out = New-Item -ItemType Directory -Force pictures
function Show([string]$Name) {
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
    [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save("$out/$Name.png")
}
"Animations of Windows here at first: $([Eye]::Moves())"
Get-CimInstance Win32_VideoController | Format-List Name, DriverVersion | Out-String
foreach ($moves in $true, $false) {
    [void][Eye]::Set(0x1043, 0, [IntPtr][int]$moves, 3)
    "Animations of Windows: $([Eye]::Moves())"
    $env:HEDGEWREN_FOLDER = "$PWD/folder-$moves"
    $browser = Start-Process $Program -PassThru -RedirectStandardError "$out/log-$moves.txt"
    for ($i = 0; $i -lt 100 -and -not $browser.MainWindowTitle; $i++) { Start-Sleep -Milliseconds 200; $browser.Refresh() }
    Start-Sleep 5
    $window = $browser.MainWindowHandle
    [void][Eye]::MoveWindow($window, 0, 0, 1010, 740, $true)
    [void][Eye]::SetForegroundWindow($window)
    Start-Sleep 2
    [Windows.Forms.SendKeys]::SendWait("^,")
    Start-Sleep 3
    Show "settings-$moves"
    $corner = [Eye+Place]::new(); [void][Eye]::ClientToScreen($window, [ref]$corner)
    $area = [Drawing.Rectangle]::new($corner.X, $corner.Y, 990, 690)
    $n = 0
    foreach ($place in (330, 250), (330, 285), (330, 320), (600, 330)) {
        $n++
        [void][Eye]::SetCursorPos($corner.X + $place[0], $corner.Y + $place[1]); Start-Sleep -Milliseconds 500
        [Eye]::Press($corner.X + $place[0], $corner.Y + $place[1], $area, "$out/press-$moves-$n", 900)
        Start-Sleep 1
    }
    Show "after-$moves"
    [void]$browser.CloseMainWindow(); [void]$browser.WaitForExit(20000)
    Get-Process hedgewren* -ErrorAction SilentlyContinue | Stop-Process -Force
}
Get-ChildItem $out/log-*.txt | ForEach-Object { $_.Name; Get-Content $_ -Tail 30 }
