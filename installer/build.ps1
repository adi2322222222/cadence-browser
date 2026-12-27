# Makes hedgewren-setup.exe from finished builds in target/release and relay/target/release:
#
#   installer/build.ps1 -Version 0.1.0 -Out release
#
# With HEDGEWREN_DEV set, which the build needs too, it is the one of Hedgewren Dev.
param([Parameter(Mandatory)][string]$Version, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$built = Resolve-Path "$PSScriptRoot/../target/release"
$program = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "hedgewren-setup-$([guid]::NewGuid())")
# There can be older ones, from before the last change of the compiler's settings.
$graphics = (Get-Item "$built/build/mozangle-*/out" | Sort-Object LastWriteTime)[-1]
Copy-Item "$built/hedgewren.exe", "$graphics/libEGL.dll", "$graphics/libGLESv2.dll" $program
Copy-Item "$PSScriptRoot/../relay/target/release/hedgewren-relay.exe" $program

# Windows looks for this one first if someone types `hedgewren` in a terminal. See crates/console.
Copy-Item "$built/hedgewren-console.exe" "$program/hedgewren.com"

# A new PC doesn't have Microsoft's C++ runtime, and installing it for everyone needs administrator
# rights. Microsoft lets programs bring their own copy.
$studio = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$dumpbin = (Get-Item "$studio\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe")[-1]
$runtime = (Get-Item "$studio\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT")[-1]
do {
    $needed = & $dumpbin /nologo /dependents (Get-Item "$program/*") |
        Select-String '^\s+(\S+140\S*\.dll)$' | ForEach-Object { $_.Matches[0].Groups[1].Value } | Sort-Object -Unique
    $missing = @($needed | Where-Object { -not (Test-Path "$program/$_") })
    $missing | ForEach-Object { Copy-Item "$runtime/$_" $program }
} while ($missing)
Get-ChildItem $program | Out-Host

$compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
$options = @("/DVersion=$Version", "/DNumber=$($Version -replace '-.*')")
if ($env:HEDGEWREN_DEV) { $options += "/DDev" }
& $compiler /Q @options "/DProgram=$program" "/O$(New-Item -ItemType Directory -Force $Out)" "$PSScriptRoot/hedgewren.iss"
Remove-Item -Recurse $program
