; Build: ISCC /DAppVersion=0.1.0-rc2 /DNumericVersion=0.1.0.0
;             /DBinaryDir=ABSOLUTE_PORTABLE_DIR /OABSOLUTE_OUTPUT_DIR dk2b.iss
#ifndef AppVersion
  #error AppVersion must contain the complete release version
#endif
#ifndef NumericVersion
  #error NumericVersion must contain MAJOR.MINOR.PATCH.0
#endif
#ifndef BinaryDir
  #error BinaryDir must point to the staged portable directory
#endif
#define AppGuid "A8C6755D-5A84-4E86-9A72-0BB3D3C19A45"
#define AppUrl "https://github.com/house-of-vanity/dk2b"

[Setup]
AppId={{{#AppGuid}}
AppName=dk2b
AppVersion={#AppVersion}
AppPublisher=Hexor
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
AppComments=Dota 2 recorder, desktop manager and external overlay
DefaultDirName={localappdata}\Programs\dk2b
DefaultGroupName=dk2b
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=dk2b-setup-{#AppVersion}-x86_64
SetupIconFile=..\assets\dk2b.ico
UninstallDisplayIcon={app}\dk2b.exe
UninstallDisplayName=dk2b
VersionInfoVersion={#NumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductName=dk2b
VersionInfoProductVersion={#NumericVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription=dk2b — Dota 2 recorder and overlay
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
english.AppDescription=Dota 2 recorder, desktop manager and external overlay
russian.AppDescription=Запись матчей Dota 2, управление записями и игровой оверлей
english.DesktopShortcut=Create a desktop shortcut
russian.DesktopShortcut=Создать ярлык на рабочем столе

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopShortcut}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinaryDir}\dk2b.exe"; DestDir: "{app}"; Flags: ignoreversion
; Dota keeps the loaded image locked. Each release gets an immutable filename;
; a reinstall reuses it instead of attempting to overwrite a running game's DLL.
Source: "{#BinaryDir}\dk2b_vulkan_layer.dll"; DestDir: "{app}"; DestName: "dk2b_vulkan_layer-{#AppVersion}.dll"; Flags: ignoreversion onlyifdoesntexist
Source: "{#BinaryDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\phosphor-LICENSE"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#BinaryDir}\NotoSansJP-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{group}\dk2b"; Filename: "{app}\dk2b.exe"; WorkingDir: "{app}"; Comment: "{cm:AppDescription}"; IconFilename: "{app}\dk2b.exe"; AppUserModelID: "cy.hexor.dk2b"
Name: "{autodesktop}\dk2b"; Filename: "{app}\dk2b.exe"; WorkingDir: "{app}"; Comment: "{cm:AppDescription}"; IconFilename: "{app}\dk2b.exe"; AppUserModelID: "cy.hexor.dk2b"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\dk2b.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\dk2b.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Khronos\Vulkan\ImplicitLayers"; ValueType: none; ValueName: "{localappdata}\Doka\Doka2 Buddy\data\vulkan\dk2b-overlay.json"; Flags: dontcreatekey uninsdeletevalue
