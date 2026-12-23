; Makes the setup program, for a person who installs Hedgewren and for updates:
;
;   ISCC /DVersion=0.1.0 /DProgram=C:\path\to\folder installer\hedgewren.iss
;
; `Program` is the folder with hedgewren.exe and its two libraries. Hedgewren goes into the person's
; own folder, so neither the setup nor an update needs administrator rights.

#define Name "Hedgewren"

[Setup]
; Windows recognises the installed copy by this, so it never changes.
AppId={{7C0C8A52-5B0E-4B0F-9C6B-2F1D9B1B6E37}
AppName={#Name}
AppVersion={#Version}
AppPublisherURL=https://github.com/adi2322222222/cadence-browser
VersionInfoVersion={#Version}
DefaultDirName={userpf}\{#Name}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
; The oldest Windows 10 that Microsoft still repairs, in its long-term edition.
MinVersion=10.0.17763
DisableDirPage=yes
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
SetupIconFile=hedgewren.ico
UninstallDisplayIcon={app}\hedgewren.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Restarting programs by itself could close windows of Hedgewren that someone is using.
CloseApplications=no
OutputBaseFilename=hedgewren-setup

[Files]
; The program comes first. If that is still running, nothing changes.
Source: "{#Program}\hedgewren.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\libEGL.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\libGLESv2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#Name}"; Filename: "{app}\hedgewren.exe"

[Run]
Filename: "{app}\hedgewren.exe"; Description: "Open {#Name}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\hedgewren.exe"; Flags: nowait; Check: StartsAgain

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\{#Name}\update"

[Code]
const
  // How long an update waits for the browser to end, in steps of a fifth of a second.
  LongestWait = 150;

function StartsAgain: Boolean;
var
  Index: Integer;
begin
  Result := False;
  for Index := 1 to ParamCount do
    if CompareText(ParamStr(Index), '/STARTAGAIN') = 0 then
      Result := True;
end;

// Windows doesn't let anyone write to a program that is running.
function IsRunning: Boolean;
var
  Browser: String;
begin
  Browser := ExpandConstant('{app}\hedgewren.exe');
  Result := False;
  if FileExists(Browser) then
    try
      TFileStream.Create(Browser, fmOpenReadWrite).Free;
    except
      Result := True;
    end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Waited: Integer;
begin
  Result := '';
  Waited := 0;
  if WizardSilent then
    while IsRunning and (Waited < LongestWait) do
    begin
      Sleep(200);
      Waited := Waited + 1;
    end;
  if IsRunning then
    Result := '{#Name} is open. Close all its windows, then go back one step and try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := not IsRunning;
  if not Result then
    SuppressibleMsgBox('{#Name} is open. Close all its windows first.', mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and
    (SuppressibleMsgBox('Do you also want to delete your bookmarks and settings?',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    DelTree(ExpandConstant('{localappdata}\{#Name}'), True, True, True);
end;
