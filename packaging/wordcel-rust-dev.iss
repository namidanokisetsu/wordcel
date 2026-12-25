#ifndef Revision
  #error Pass /DRevision=<git revision> after building the release binary
#endif

[Setup]
AppId={{E8916C6F-F9A7-4F02-9BD1-44506C7EF195}
AppName=Wordcel Rust Dev
AppVersion={#Revision}
AppPublisher=Wordcel contributors
DefaultDirName={localappdata}\Programs\Wordcel Rust Dev
PrivilegesRequired=lowest
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist\rust-dev
OutputBaseFilename=wordcel-rust-dev-{#Revision}-windows-x64-setup
SetupIconFile=..\experiments\wordcel-web\resources\icon.ico
UninstallDisplayIcon={app}\wordcel.exe
DisableDirPage=yes
DisableProgramGroupPage=yes
WizardStyle=modern
Compression=lzma2
CloseApplicationsFilter=wordcel.exe

[Files]
Source: "..\experiments\wordcel-web\target\release\wordcel-web.exe"; DestDir: "{app}"; DestName: "wordcel.exe"; Flags: ignoreversion
Source: "..\build\package\resources\dictionaries\*"; DestDir: "{app}\resources\dictionaries"; Flags: ignoreversion
Source: "..\build\package\resources\ema\*"; DestDir: "{app}\resources\ema"; Flags: ignoreversion

#ifdef PaddleDir
Source: "{#PaddleDir}\onnxruntime.dll"; DestDir: "{app}\resources\paddle"; Flags: ignoreversion
Source: "{#PaddleDir}\det.onnx"; DestDir: "{app}\resources\paddle"; Flags: ignoreversion
Source: "{#PaddleDir}\rec.onnx"; DestDir: "{app}\resources\paddle"; Flags: ignoreversion
Source: "{#PaddleDir}\alphabet.json"; DestDir: "{app}\resources\paddle"; Flags: ignoreversion
Source: "{#PaddleDir}\*.txt"; DestDir: "{app}\resources\paddle"; Flags: ignoreversion
#endif

[Tasks]
Name: "desktopicon"; Description: "Desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start in the tray at sign-in"; Flags: unchecked

[Icons]
Name: "{autoprograms}\Wordcel Rust Dev"; Filename: "{app}\wordcel.exe"
Name: "{autodesktop}\Wordcel Rust Dev"; Filename: "{app}\wordcel.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Wordcel Rust Dev"; ValueType: string; ValueData: """{app}\wordcel.exe"" --background"; Flags: uninsdeletevalue; Tasks: startup
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Wordcel Rust Dev"; Flags: deletevalue; Tasks: not startup

[Run]
Filename: "{app}\wordcel.exe"; Description: "Open Wordcel Rust Dev"; Flags: nowait postinstall skipifsilent

[Code]
procedure InitializeWizard;
begin
  if FileExists(ExpandConstant('{localappdata}\Programs\Wordcel Rust Dev\wordcel.exe')) then
  begin
    if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Wordcel Rust Dev') then
      WizardSelectTasks('startup')
    else
      WizardSelectTasks('!startup');
  end;
end;
