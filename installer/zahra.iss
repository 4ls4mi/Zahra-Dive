; Zahra installer (Inno Setup 6). Build: iscc /DVersion=0.1.0 installer\zahra.iss
; after `cargo build --release --workspace`. Installs for this user only (no admin needed).
#ifndef Version
  #define Version "0.1.0"
#endif

[Setup]
#ifdef Test
; a test build: its own app ID and no shortcuts, so it can never touch a real install
AppId={{0D7E3A51-6C2B-4F43-9E0A-3B1E5A7C9D11}
#else
AppId={{C9FAF1AC-836B-4753-971B-8723D29D8FAF}
#endif
AppName=Zahra
AppVersion={#Version}
AppVerName=Zahra {#Version}
AppPublisher=ALSAMI AI
AppPublisherURL=https://github.com/4ls4mi/Zahra-Dive
AppSupportURL=https://github.com/4ls4mi/Zahra-Dive/issues
AppUpdatesURL=https://github.com/4ls4mi/Zahra-Dive/releases
DefaultDirName={localappdata}\Programs\Zahra
DefaultGroupName=Zahra
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\Output
OutputBaseFilename=Zahra-{#Version}-Setup
SetupIconFile=..\crates\studio-desktop\assets\zahra.ico
UninstallDisplayIcon={app}\zahra.ico
UninstallDisplayName=Zahra
Compression=lzma2/ultra
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE

[Tasks]
Name: "voice"; Description: "Set up voice so she can hear you (installs Python packages and a 1.6 GB speech model)"
Name: "models"; Description: "Model providers (FCC): use OpenAI, Gemini, OpenRouter, Ollama, LM Studio and others (downloads about 400 MB)"
Name: "desktopicon"; Description: "Put Zahra on the desktop"
Name: "startup"; Description: "Start Zahra when I sign in to Windows"; Flags: unchecked

[Files]
Source: "..\target\release\AlsamiStudio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\studio-engine.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\app\whisper_server.py"; DestDir: "{app}\app"; Flags: ignoreversion
Source: "..\app\whisper_live.py"; DestDir: "{app}\app"; Flags: ignoreversion
Source: "..\models.json"; DestDir: "{app}"; Flags: onlyifdoesntexist
Source: "..\scripts\setup-voice.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\setup-models.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\scripts\use-existing.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "..\fcc\*"; DestDir: "{app}\fcc"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\vinput\*"; DestDir: "{app}\tools\bin"; Flags: ignoreversion
Source: "..\crates\studio-desktop\assets\zahra.ico"; DestDir: "{app}"; Flags: ignoreversion

#ifndef Test
[Icons]
Name: "{userprograms}\Zahra"; Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userprograms}\Zahra - set up voice"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-voice.ps1"" -Root ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userprograms}\Zahra - set up model providers"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-models.ps1"" -Root ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userprograms}\Zahra - use voice and model files I already have"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File ""{app}\scripts\use-existing.ps1"" -Root ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userdesktop}\Zahra"; Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"; Tasks: desktopicon
Name: "{userstartup}\Zahra"; Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"; Tasks: startup

#endif

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-voice.ps1"" -Root ""{app}"""; StatusMsg: "Setting up voice (this can take a few minutes)..."; Tasks: voice; Check: not VoiceReady and not IsUpdate
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-models.ps1"" -Root ""{app}"""; StatusMsg: "Setting up model providers (this can take a few minutes)..."; Tasks: models; Check: not ModelsReady and not IsUpdate
Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; Description: "Start Zahra"; Flags: nowait postinstall

[UninstallDelete]
Type: filesandordirs; Name: "{app}\tools"
Type: filesandordirs; Name: "{app}\fcc"

[Code]
var
  ExistPage: TInputDirWizardPage;

function IsUpdate: Boolean;
begin
  { Zahra's own updater passes /UPDATE=1: an update only replaces the app, it never downloads voice or models }
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

function WhisperIn(Dir: String): Boolean;
begin
  Result := (Dir <> '') and FileExists(AddBackslash(Dir) + 'venv\Scripts\python.exe') and
            FileExists(AddBackslash(Dir) + 'models\large-v3-turbo\model.bin');
end;

function FccIn(Dir: String): Boolean;
begin
  Result := (Dir <> '') and FileExists(AddBackslash(Dir) + '.venv\Scripts\fcc-server.exe');
end;

function VoiceReady: Boolean;
begin
  Result := WhisperIn(ExpandConstant('{app}\tools\whisper-fast'));
end;

function ModelsReady: Boolean;
begin
  Result := FccIn(ExpandConstant('{app}\tools\fcc'));
end;

{ ALSAMI AI Code Studio, if it is on this PC: its Whisper and FCC can be reused }
function StudioRoot: String;
var
  S: AnsiString;
begin
  Result := '';
  if LoadStringFromFile(ExpandConstant('{localappdata}\CodeStudio\root.txt'), S) then
    Result := Trim(String(S));
end;

procedure InitializeWizard;
var
  Root: String;
begin
  ExistPage := CreateInputDirPage(wpSelectTasks,
    'Voice and model files you already have',
    'Use what is already on this PC, and skip the big downloads.',
    'If you already have these (for example from ALSAMI AI Code Studio), choose their folders. Zahra links to them: nothing is copied or downloaded.' + #13#10 + #13#10 +
    'Leave a box empty to download that part instead. You can change this later from the Start menu: "Zahra - use voice and model files I already have".',
    False, '');
  ExistPage.Add('Whisper folder, for hearing (it holds "venv" and "models\large-v3-turbo"):');
  ExistPage.Add('FCC folder, for model providers (it holds ".venv\Scripts\fcc-server.exe"):');
  Root := StudioRoot;
  if (Root <> '') and WhisperIn(AddBackslash(Root) + 'tools\whisper-fast') then
    ExistPage.Values[0] := AddBackslash(Root) + 'tools\whisper-fast';
  if (Root <> '') and FccIn(AddBackslash(Root) + 'free-claude-code') then
    ExistPage.Values[1] := AddBackslash(Root) + 'free-claude-code';
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if PageID = ExistPage.ID then
    Result := not ((WizardIsTaskSelected('voice') and not VoiceReady) or (WizardIsTaskSelected('models') and not ModelsReady));
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = ExistPage.ID then
  begin
    if (Trim(ExistPage.Values[0]) <> '') and not WhisperIn(Trim(ExistPage.Values[0])) then
    begin
      MsgBox('That folder is not a Whisper folder.' + #13#10 + #13#10 +
        'Choose the folder that holds both:' + #13#10 + '  venv\Scripts\python.exe' + #13#10 + '  models\large-v3-turbo\model.bin' + #13#10 + #13#10 +
        'In ALSAMI AI Code Studio it is "tools\whisper-fast". Or leave the box empty to download it.', mbError, MB_OK);
      Result := False;
    end
    else if (Trim(ExistPage.Values[1]) <> '') and not FccIn(Trim(ExistPage.Values[1])) then
    begin
      MsgBox('That folder is not an FCC folder.' + #13#10 + #13#10 +
        'Choose the folder that holds .venv\Scripts\fcc-server.exe.' + #13#10 + #13#10 +
        'In ALSAMI AI Code Studio it is "free-claude-code". Or leave the box empty to download it.', mbError, MB_OK);
      Result := False;
    end;
  end;
end;

{ Point Zahra's folder at an existing one (a junction: no copy, no admin rights). A half-finished
  download in its place is removed first; a junction is only unlinked, never emptied. }
procedure LinkTo(Link, Target: String);
var
  Code: Integer;
begin
  if DirExists(Link) then
  begin
    Exec(ExpandConstant('{cmd}'), '/c rmdir "' + Link + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
    if DirExists(Link) then
      Exec(ExpandConstant('{cmd}'), '/c rmdir /s /q "' + Link + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
  ForceDirectories(ExtractFileDir(Link));
  Exec(ExpandConstant('{cmd}'), '/c mklink /J "' + Link + '" "' + Target + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  W, F: String;
begin
  if (CurStep = ssInstall) and not IsUpdate then
  begin
    W := Trim(ExistPage.Values[0]);
    F := Trim(ExistPage.Values[1]);
    if WhisperIn(W) and not VoiceReady then
      LinkTo(ExpandConstant('{app}\tools\whisper-fast'), RemoveBackslashUnlessRoot(W));
    if FccIn(F) and not ModelsReady then
      LinkTo(ExpandConstant('{app}\tools\fcc'), RemoveBackslashUnlessRoot(F));
  end;
end;

{ Before files are removed: unlink folders that point elsewhere, so removing Zahra never touches the
  Whisper or FCC she was linked to. "rmdir" without /s only removes a link or an empty folder. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    Exec(ExpandConstant('{cmd}'), '/c rmdir "' + ExpandConstant('{app}\tools\whisper-fast') + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
    Exec(ExpandConstant('{cmd}'), '/c rmdir "' + ExpandConstant('{app}\tools\fcc') + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
end;
