; Zahra installer (Inno Setup 6). Build: iscc /DVersion=0.1.0 installer\zahra.iss
; after `cargo build --release --workspace`. Installs for this user only (no admin needed).
#ifndef Version
  #define Version "0.1.0"
#endif

[Setup]
AppId={{C9FAF1AC-836B-4753-971B-8723D29D8FAF}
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
Source: "..\fcc\*"; DestDir: "{app}\fcc"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\vinput\*"; DestDir: "{app}\tools\bin"; Flags: ignoreversion
Source: "..\crates\studio-desktop\assets\zahra.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Zahra"; Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userprograms}\Zahra - set up voice"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-voice.ps1"" -Root ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userprograms}\Zahra - set up model providers"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-models.ps1"" -Root ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"
Name: "{userdesktop}\Zahra"; Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"; Tasks: desktopicon
Name: "{userstartup}\Zahra"; Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; IconFilename: "{app}\zahra.ico"; Tasks: startup

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-voice.ps1"" -Root ""{app}"""; StatusMsg: "Setting up voice (this can take a few minutes)..."; Tasks: voice; Check: not VoiceReady
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\setup-models.ps1"" -Root ""{app}"""; StatusMsg: "Setting up model providers (this can take a few minutes)..."; Tasks: models; Check: not ModelsReady
Filename: "{app}\AlsamiStudio.exe"; Parameters: "--deskdive"; WorkingDir: "{app}"; Description: "Start Zahra"; Flags: nowait postinstall

[UninstallDelete]
Type: filesandordirs; Name: "{app}\tools"
Type: filesandordirs; Name: "{app}\fcc"

[Code]
function VoiceReady: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\tools\whisper-fast\venv\Scripts\python.exe')) and
            FileExists(ExpandConstant('{app}\tools\whisper-fast\models\large-v3-turbo\model.bin'));
end;

function ModelsReady: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\tools\fcc\.venv\Scripts\fcc-server.exe'));
end;
