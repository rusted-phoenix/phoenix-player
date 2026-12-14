; Phoenix Player Windows installer (Inno Setup 6).
;
; Built by tools\package-windows.ps1, which passes the version and paths:
;   ISCC /DAppVersion=0.1.0 /DSourceDir=<Release folder> /DOutputDir=<dist> phoenix.iss
;
; Per-user install (no admin prompt) into %LOCALAPPDATA%\Programs\Phoenix Player.
; Settings and history live in %LOCALAPPDATA%\Phoenix Player and are kept on
; uninstall and upgrade.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\build\windows\x64\runner\Release"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\..\dist"
#endif

#define AppName "Phoenix Player"
#define AppExe "phoenix.exe"
#define TorrentProgId "PhoenixPlayer.torrent"

[Setup]
; Never change AppId: upgrades and uninstall find the installed copy by it.
AppId={{6C5F0C0A-64BE-4ABB-BB1D-704DAC570EBC}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Phoenix Player Contributors
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=Phoenix-windows-x64-setup
SetupIconFile=..\runner\resources\app_icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
ShowLanguageDialog=auto

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"

[CustomMessages]
english.AssocTorrent=Open .torrent files with {#AppName}
german.AssocTorrent=.torrent-Dateien mit {#AppName} öffnen
spanish.AssocTorrent=Abrir archivos .torrent con {#AppName}
french.AssocTorrent=Ouvrir les fichiers .torrent avec {#AppName}
italian.AssocTorrent=Apri i file .torrent con {#AppName}
english.TorrentFileType=Torrent file
german.TorrentFileType=Torrent-Datei
spanish.TorrentFileType=Archivo torrent
french.TorrentFileType=Fichier torrent
italian.TorrentFileType=File torrent

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "torrentassoc"; Description: "{cm:AssocTorrent}"

[InstallDelete]
; Flutter assets of the previous version; the new build brings its own.
Type: filesandordirs; Name: "{app}\data"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Adds Phoenix to "Open with" for .torrent without taking over another app's default.
Root: HKA; Subkey: "Software\Classes\.torrent\OpenWithProgids"; ValueType: string; ValueName: "{#TorrentProgId}"; ValueData: ""; Flags: uninsdeletevalue; Tasks: torrentassoc
Root: HKA; Subkey: "Software\Classes\{#TorrentProgId}"; ValueType: string; ValueName: ""; ValueData: "{cm:TorrentFileType}"; Flags: uninsdeletekey; Tasks: torrentassoc
Root: HKA; Subkey: "Software\Classes\{#TorrentProgId}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: torrentassoc
Root: HKA; Subkey: "Software\Classes\{#TorrentProgId}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: torrentassoc
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".torrent"; ValueData: ""

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; In-app update: the app runs this installer with /VERYSILENT /RELAUNCH=1 and quits;
; start the new version again when the update is done.
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: RelaunchAfterUpdate

[Code]
function RelaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
