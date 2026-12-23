; Makes the setup program, for a person who installs Hedgewren and for updates:
;
;   ISCC /DVersion=0.1.0 /DNumber=0.1.0 /DProgram=C:\path\to\folder installer\hedgewren.iss
;
; /DDev makes the one of Hedgewren Dev, which can be installed next to Hedgewren. `Number` is the
; version without words, because Windows wants only numbers in the details of a file.
; installer/build.ps1 fills the folder `Program` and calls this. Hedgewren goes into the person's own
; folder, so neither the setup nor an update needs administrator rights.
;
; A person sees one page with one button, and then the browser. The license asks nothing of someone
; who only uses the program, so there is no page to agree to.

; Windows recognises an installed copy by its `Id`, so that never changes. The program itself knows
; its name from crates/core/src/edition.rs.
#ifdef Dev
  #define Name "Hedgewren Dev"
  #define Id "{{D90F4E1B-3C57-4B0A-8E52-6A7C1F9B2D48}"
  #define Picture "hedgewren-dev"
  #define About "The newest work on Hedgewren, to try it out"
#else
  #define Name "Hedgewren"
  #define Id "{{7C0C8A52-5B0E-4B0F-9C6B-2F1D9B1B6E37}"
  #define Picture "hedgewren"
  #define About "A private web browser"
#endif

[Setup]
AppId={#Id}
AppName={#Name}
AppVersion={#Version}
AppPublisherURL=https://github.com/adi2322222222/cadence-browser
VersionInfoVersion={#Number}
DefaultDirName={userpf}\{#Name}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
; The oldest Windows 10 that Microsoft still repairs, in its long-term edition.
MinVersion=10.0.17763
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
SetupIconFile={#Picture}.ico
UninstallDisplayIcon={app}\hedgewren.exe
WizardStyle=modern
WizardSmallImageFile={#Picture}.bmp
Compression=lzma2/max
SolidCompression=yes
; Restarting programs by itself could close windows of Hedgewren that someone is using.
CloseApplications=no
OutputBaseFilename=hedgewren-setup

[Messages]
SetupWindowTitle=Install {#Name}
WizardSelectTasks=Install {#Name}
SelectTasksDesc={#About}
SelectTasksLabel2={#Name} goes into your own folder and opens as soon as it is installed.

[Files]
; The program comes first. If that is still running, nothing changes.
Source: "{#Program}\hedgewren.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"

[Icons]
Name: "{userprograms}\{#Name}"; Filename: "{app}\hedgewren.exe"
; An update doesn't bring back an icon that the person has thrown away.
Name: "{userdesktop}\{#Name}"; Filename: "{app}\hedgewren.exe"; Tasks: desktop; Check: not WizardSilent

[Run]
; Page processes run in a container that can't read this folder, but they need Microsoft's runtime
; from it. The long number is every program in such a container.
Filename: "{sys}\icacls.exe"; Parameters: """{app}\*140*.dll"" /grant *S-1-15-2-2:(RX)"; Flags: runhidden
Filename: "{app}\hedgewren.exe"; Flags: nowait skipifsilent
Filename: "{app}\hedgewren.exe"; Flags: nowait; Check: StartsAgain

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\{#Name}\update"

[Code]
const
  // How long an update waits for the browser to end, in steps of a fifth of a second.
  LongestWait = 150;

procedure CurPageChanged(Page: Integer);
begin
  if Page = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

function StartsAgain: Boolean;
var
  Index: Integer;
begin
  Result := False;
  for Index := 1 to ParamCount do
    if CompareText(ParamStr(Index), '/STARTAGAIN') = 0 then
      Result := True;
end;

function CanOpen(Share: Word): Boolean;
var
  Browser: String;
begin
  Browser := ExpandConstant('{app}\hedgewren.exe');
  Result := True;
  if FileExists(Browser) then
    try
      TFileStream.Create(Browser, fmOpenReadWrite or Share).Free;
    except
      Result := False;
    end;
end;

// Windows doesn't let anyone write to a program that is running.
function IsRunning: Boolean;
begin
  Result := not CanOpen(fmShareDenyNone);
end;

// Windows itself, such as its virus scanner, often reads a program for some seconds after it ended.
procedure WaitForReaders;
var
  Waited: Integer;
begin
  Waited := 0;
  while not IsRunning and not CanOpen(fmShareExclusive) and (Waited < LongestWait) do
  begin
    Sleep(200);
    Waited := Waited + 1;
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
  WaitForReaders;
  Result := not IsRunning;
  if not Result then
    SuppressibleMsgBox('{#Name} is open. Close all its windows first.', mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and
    (SuppressibleMsgBox('Do you also want to delete your bookmarks, history, sign-ins and settings?',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    DelTree(ExpandConstant('{localappdata}\{#Name}'), True, True, True);
end;
