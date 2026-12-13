; FastDeck installer (Inno Setup 6).
; Build: iscc /DAppVersion=0.2.0 installer\fastdeck.iss  ->  target\installer\FastDeck-Setup.exe
;
; Installs per user (no admin prompt) into %LOCALAPPDATA%\Programs\FastDeck, so the
; built-in self-updater can still replace fastdeck.exe in place.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6B0E5F3A-2C1D-4E8B-9A57-FA57DEC00001}
AppName=FastDeck
AppVersion={#AppVersion}
AppVerName=FastDeck {#AppVersion}
AppPublisher=FastDeck
AppPublisherURL=https://github.com/gcole14/FastDeck
AppSupportURL=https://github.com/gcole14/FastDeck/issues
AppUpdatesURL=https://github.com/gcole14/FastDeck/releases
DefaultDirName={localappdata}\Programs\FastDeck
DefaultGroupName=FastDeck
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\target\installer
OutputBaseFilename=FastDeck-Setup
SetupIconFile=..\assets\fastdeck.ico
UninstallDisplayIcon={app}\fastdeck.exe
UninstallDisplayName=FastDeck
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
AppMutex=Local\FastDeckSingleInstanceMutex
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "Start FastDeck with Windows (minimized to tray)"; GroupDescription: "Startup:"

[Files]
Source: "..\target\release\fastdeck.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\FastDeck"; Filename: "{app}\fastdeck.exe"
Name: "{autodesktop}\FastDeck"; Filename: "{app}\fastdeck.exe"; Tasks: desktopicon

[Registry]
; Same value the in-app "Start with Windows" setting writes, so the two stay in sync.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FastDeck"; ValueData: """{app}\fastdeck.exe"" --minimized"; Tasks: startup; Flags: uninsdeletevalue
; Remove the startup entry on uninstall even if it was turned on later from inside the app.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "FastDeck"; ValueType: none; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\fastdeck.exe"; Description: "{cm:LaunchProgram,FastDeck}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Leftovers from the self-updater's atomic swap.
Type: files; Name: "{app}\fastdeck.exe.old"
Type: files; Name: "{app}\fastdeck.exe.new"
