# Opens 20 real sites and, if the browser then doesn't end, shows what it is waiting for.
$ErrorActionPreference = "Stop"
$debugger = "${env:ProgramFiles(x86)}\Windows Kits\10\Debuggers\x64\cdb.exe"
$env:_NT_SYMBOL_PATH = "$PWD\target\release;srv*"
$env:RUST_LOG = "error,servo_constellation=debug"

$browser = Start-Process target/release/cadence.exe (@("--check") + (Get-Content tests/sites.txt)) `
    -PassThru -NoNewWindow -RedirectStandardOutput closing.txt -RedirectStandardError closing.log
while (-not $browser.HasExited -and -not (Select-String "pages loaded" closing.txt -Quiet)) { Start-Sleep 1 }
Start-Sleep 10
Get-Content closing.txt
if ($browser.HasExited) {
    "The browser ended by itself."
} else {
    foreach ($process in Get-CimInstance Win32_Process -Filter "Name = 'cadence.exe'") {
        "Process $($process.ProcessId), started by $($process.ParentProcessId)"
        $file = "stacks-$($process.ProcessId).txt"
        & $debugger -pv -p $process.ProcessId -logo $file -c "~*k 40; qd" | Out-Null
        Get-Content $file | Select-String -NotMatch "^ModLoad|^\s*$|Gallery|^\(Inline"
    }
}
Get-Content closing.log -Tail 400
Get-Process cadence -ErrorAction SilentlyContinue | Stop-Process
