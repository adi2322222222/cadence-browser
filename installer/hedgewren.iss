; Makes the setup program, for a person who installs Hedgewren and for updates:
;
;   ISCC /DVersion=0.1.0 /DNumber=0.1.0 /DProgram=C:\path\to\folder installer\hedgewren.iss
;
; /DDev makes the one of Hedgewren Dev, which can be installed next to Hedgewren. `Number` is the
; version without words, because Windows wants only numbers in the details of a file.
; installer/build.ps1 fills the folder `Program` and calls this. Hedgewren goes into the person's own
; folder, so neither the setup nor an update needs administrator rights.
;
; With /AHEAD, it only puts the new version into the folder `next`, also while the browser is open.
; Hedgewren updates itself like that, and puts it in place when its window closes. See
; crates/updater/src/place.rs.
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
AppPublisherURL=https://github.com/hedgewren/hedgewren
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
Source: "{#Program}\hedgewren.exe"; DestDir: "{code:Target}"; Flags: ignoreversion
Source: "{#Program}\hedgewren.com"; DestDir: "{code:Target}"; Flags: ignoreversion
Source: "{#Program}\hedgewren-relay.exe"; DestDir: "{code:Target}"; Flags: ignoreversion
Source: "{#Program}\*.dll"; DestDir: "{code:Target}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{code:Target}"; Flags: ignoreversion

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"

[Icons]
Name: "{userprograms}\{#Name}"; Filename: "{app}\hedgewren.exe"
; An update doesn't bring back an icon that the person has thrown away.
Name: "{userdesktop}\{#Name}"; Filename: "{app}\hedgewren.exe"; Tasks: desktop; Check: not WizardSilent

[Run]
; Page processes run in a container that can't read this folder, but they need Microsoft's runtime
; from it. The long number is every program in such a container.
Filename: "{sys}\icacls.exe"; Parameters: """{code:Target}\*140*.dll"" /grant *S-1-15-2-2:(RX)"; Flags: runhidden
Filename: "{app}\hedgewren.exe"; Flags: nowait skipifsilent
Filename: "{app}\hedgewren.exe"; Flags: nowait; Check: StartsAgain

[UninstallRun]
; Otherwise, AI programs would go on looking for it.
Filename: "{app}\hedgewren.exe"; Parameters: "--disconnect"; RunOnceId: "Disconnect"; Flags: runhidden

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\{#Name}\update"
Type: files; Name: "{localappdata}\{#Name}\window"
Type: files; Name: "{localappdata}\{#Name}\icon"
; The list of what was installed has the files of an update only in the folder `next`.
Type: filesandordirs; Name: "{app}\next"
Type: files; Name: "{app}\*.dll"
Type: files; Name: "{app}\*.com"
Type: files; Name: "{app}\hedgewren*.exe"
Type: files; Name: "{app}\LICENSE"

[Code]
const
  // How long an update waits for the browser to end, in steps of a fifth of a second.
  LongestWait = 150;

var
  // Where the version went that an agent still uses.
  Earlier: String;

procedure CurPageChanged(Page: Integer);
begin
  if Page = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

function HasOption(Name: String): Boolean;
var
  Index: Integer;
begin
  Result := False;
  for Index := 1 to ParamCount do
    if CompareText(ParamStr(Index), Name) = 0 then
      Result := True;
end;

// Versions that don't know /AHEAD yet update with this.
function StartsAgain: Boolean;
begin
  Result := HasOption('/STARTAGAIN');
end;

function IsAhead: Boolean;
begin
  Result := HasOption('/AHEAD');
end;

function Target(Param: String): String;
begin
  Result := ExpandConstant('{app}');
  if IsAhead then
    Result := Result + '\next';
end;

function Browser: String;
begin
  Result := ExpandConstant('{app}\hedgewren.exe');
end;

function CanOpen(Name: String; Share: Word): Boolean;
begin
  Result := True;
  if FileExists(Name) then
    try
      TFileStream.Create(Name, fmOpenReadWrite or Share).Free;
    except
      Result := False;
    end;
end;

// Windows doesn't let anyone write to a program that is running.
function IsRunning: Boolean;
begin
  Result := not CanOpen(Browser, fmShareDenyNone);
end;

// A window keeps this file open. Without it, the version is older than this rule.
function IsWindowOpen: Boolean;
var
  Mark: String;
begin
  Mark := ExpandConstant('{localappdata}\{#Name}\window');
  Result := IsRunning and not (FileExists(Mark) and CanOpen(Mark, fmShareExclusive));
end;

procedure MoveProgram(From, Target: String);
var
  Found: TFindRec;
begin
  RenameFile(From + '\hedgewren.exe', Target + '\hedgewren.exe');
  RenameFile(From + '\hedgewren.com', Target + '\hedgewren.com');
  if FindFirst(From + '\*.dll', Found) then
    try
      repeat
        RenameFile(From + '\' + Found.Name, Target + '\' + Found.Name);
      until not FindNext(Found);
    finally
      FindClose(Found);
    end;
end;

// AI programs keep Hedgewren running for as long as they are open themselves, which can be weeks.
// Windows lets us move a program that is running, so the agent goes on with its own version.
procedure MoveAside;
var
  Number: Integer;
begin
  Number := 1;
  while DirExists(ExpandConstant('{app}\earlier-') + IntToStr(Number)) do
    Number := Number + 1;
  Earlier := ExpandConstant('{app}\earlier-') + IntToStr(Number);
  CreateDir(Earlier);
  MoveProgram(ExpandConstant('{app}'), Earlier);
end;

// Deletes the versions that were moved aside, and says whether an agent still uses one.
function IsEarlierRunning: Boolean;
var
  Found: TFindRec;
  Folder: String;
begin
  Result := False;
  if FindFirst(ExpandConstant('{app}\earlier-*'), Found) then
    try
      repeat
        Folder := ExpandConstant('{app}\') + Found.Name;
        if CanOpen(Folder + '\hedgewren.exe', fmShareDenyNone) then
          DelTree(Folder, True, True, True)
        else
          Result := True;
      until not FindNext(Found);
    finally
      FindClose(Found);
    end;
end;

// Windows itself, such as its virus scanner, often reads a program for some seconds after it ended.
procedure WaitForReaders;
var
  Waited: Integer;
begin
  Waited := 0;
  while not IsRunning and not CanOpen(Browser, fmShareExclusive) and (Waited < LongestWait) do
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
  // Something that waits there would be older than this one, or not complete.
  DelTree(ExpandConstant('{app}\next'), True, True, True);
  if IsAhead then
    Exit;
  Waited := 0;
  if WizardSilent then
    while IsWindowOpen and (Waited < LongestWait) do
    begin
      Sleep(200);
      Waited := Waited + 1;
    end;
  IsEarlierRunning;
  if IsWindowOpen then
    Result := '{#Name} is open. Close all its windows, then go back one step and try again.'
  else if IsRunning then
    MoveAside;
end;

// If something went wrong, the version from before comes back.
procedure DeinitializeSetup;
begin
  if (Earlier <> '') and not FileExists(Browser) then
    MoveProgram(Earlier, ExtractFileDir(Earlier));
end;

function InitializeUninstall: Boolean;
begin
  WaitForReaders;
  Result := not IsRunning and not IsEarlierRunning;
  if not Result then
    SuppressibleMsgBox('{#Name} is open. Close all its windows first, and quit AI programs that use it.',
      mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and
    (SuppressibleMsgBox('Do you also want to delete your bookmarks, history, sign-ins and settings?',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    DelTree(ExpandConstant('{localappdata}\{#Name}'), True, True, True);
end;
