; Combined Windows installer: one buddy.exe host with selectable game plugins.
; Build: ISCC /DAppVersion=0.1.0-rc2 /DNumericVersion=0.1.0.0
;             /DBinaryDir=ABSOLUTE_PORTABLE_DIR /OABSOLUTE_OUTPUT_DIR buddy.iss
#ifndef AppVersion
  #error AppVersion must contain the complete release version
#endif
#ifndef NumericVersion
  #error NumericVersion must contain MAJOR.MINOR.PATCH.0
#endif
#ifndef BinaryDir
  #error BinaryDir must point to the staged portable directory
#endif
; Same AppId as the former dk2b-only installer, so it upgrades in place.
#define AppGuid "A8C6755D-5A84-4E86-9A72-0BB3D3C19A45"
#define AppUrl "https://github.com/house-of-vanity/dk2b"
#define BuddySHA256 GetSHA256OfFile(AddBackslash(BinaryDir) + "buddy.exe")

[Setup]
AppId={{{#AppGuid}}
AppName=Buddy
AppVersion={#AppVersion}
AppPublisher=Hexor
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
AppComments=Dota 2 and Ravenswatch companion with in-game overlay
DefaultDirName={localappdata}\Programs\dk2b
DefaultGroupName=Buddy
UsePreviousGroup=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Kept for the shared WinGet publisher, which registers this asset name.
OutputBaseFilename=dk2b-setup-{#AppVersion}-x86_64
SetupIconFile=..\assets\dk2b.ico
UninstallDisplayIcon={app}\buddy.exe
UninstallDisplayName=Buddy
VersionInfoVersion={#NumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductName=Buddy
VersionInfoProductVersion={#NumericVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription=Buddy — Dota 2 and Ravenswatch companion
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
AlwaysShowComponentsList=yes
UsePreviousSetupType=yes
CloseApplications=no
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
english.AppDescription=Dota 2 and Ravenswatch companion with in-game overlay
russian.AppDescription=Помощник для Dota 2 и Ravenswatch с игровым оверлеем
english.DesktopShortcut=Create a desktop shortcut
russian.DesktopShortcut=Создать ярлык на рабочем столе
english.TypeFull=Dota 2 and Ravenswatch
russian.TypeFull=Dota 2 и Ravenswatch
english.TypeDota=Dota 2 only
russian.TypeDota=Только Dota 2
english.TypeRaven=Ravenswatch only
russian.TypeRaven=Только Ravenswatch
english.TypeCore=Buddy only (no game plugins)
russian.TypeCore=Только Buddy (без игровых плагинов)
english.TypeCustom=Custom installation
russian.TypeCustom=Выборочная установка
english.CompCore=Buddy (required)
russian.CompCore=Buddy (обязательно)
english.ComponentsTitle=Choose components
russian.ComponentsTitle=Выбор компонентов
english.ComponentsPrompt=Choose which game plugins to install
russian.ComponentsPrompt=Выберите игровые плагины
english.ComponentsHint=Buddy is required. Select any game plugins you want to enable. You can change this selection by running the installer again.
russian.ComponentsHint=Buddy обязателен. Выберите нужные игровые плагины. Повторный запуск установщика позволит изменить этот выбор.
english.CompDota=Dota 2 plugin — recorder, draft helper and overlay
russian.CompDota=Плагин Dota 2 — запись матчей, помощь в драфте и оверлей
english.CompRaven=Ravenswatch plugin — run recorder, suggestions and overlay
russian.CompRaven=Плагин Ravenswatch — запись забегов, подсказки и оверлей
english.RavenFolderTitle=Ravenswatch folder
russian.RavenFolderTitle=Папка Ravenswatch
english.RavenFolderPrompt=Where is Ravenswatch installed?
russian.RavenFolderPrompt=Где установлена Ravenswatch?
english.RavenFolderHint=Select the folder containing Ravenswatch.exe. In Steam, use Manage > Browse local files.
russian.RavenFolderHint=Укажите папку с Ravenswatch.exe. В Steam: Управление > Просмотреть локальные файлы.
english.RavenFolderLabel=Game folder
russian.RavenFolderLabel=Папка игры
english.RavenFolderMissing=Select the Steam folder containing Ravenswatch.exe.
russian.RavenFolderMissing=Укажите папку Steam, в которой находится Ravenswatch.exe.
english.RavenPlay=Ravenswatch with Buddy
russian.RavenPlay=Ravenswatch с Buddy
english.CloseBuddy=Close all Buddy instances (including the tray app and recorder) and retry. Setup will not stop a running game or recorder automatically.
russian.CloseBuddy=Закройте все экземпляры Buddy (включая приложение в трее и запись матчей) и повторите попытку. Установщик не завершает игру или запись автоматически.
english.WrongBinary=The installed Buddy executable does not match this installer. Close all Buddy instances and run setup again.
russian.WrongBinary=Установленный исполняемый файл Buddy не соответствует этому установщику. Закройте все экземпляры Buddy и повторите установку.
english.SaveFailed=Could not save installer choices.
russian.SaveFailed=Не удалось сохранить выбор установщика.

[Types]
Name: "full"; Description: "{cm:TypeFull}"
Name: "dota"; Description: "{cm:TypeDota}"
Name: "ravenswatch"; Description: "{cm:TypeRaven}"
Name: "core"; Description: "{cm:TypeCore}"
Name: "custom"; Description: "{cm:TypeCustom}"; Flags: iscustom

[Components]
Name: "buddy"; Description: "{cm:CompCore}"; Types: full dota ravenswatch core custom; Flags: fixed
Name: "dota2"; Description: "{cm:CompDota}"; Types: full dota; Flags: disablenouninstallwarning
Name: "ravenswatch"; Description: "{cm:CompRaven}"; Types: full ravenswatch; Flags: disablenouninstallwarning

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopShortcut}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinaryDir}\buddy.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs
; Either game may use Vulkan; Dota can keep the loaded image locked.
; Each release gets an immutable filename;
; a reinstall reuses it instead of attempting to overwrite a running game's DLL.
Source: "{#BinaryDir}\dk2b_vulkan_layer.dll"; DestDir: "{app}"; DestName: "dk2b_vulkan_layer-{#AppVersion}.dll"; Components: dota2 or ravenswatch; Flags: ignoreversion onlyifdoesntexist

[InstallDelete]
; Executable of the former dk2b-only installer.
Type: files; Name: "{app}\dk2b.exe"
Type: files; Name: "{group}\dk2b.lnk"
Type: files; Name: "{autodesktop}\dk2b.lnk"
; Versions predating the combined host used the dk2b Start menu group.
Type: files; Name: "{userprograms}\dk2b\dk2b.lnk"
Type: files; Name: "{userprograms}\dk2b\Buddy.lnk"
Type: files; Name: "{userprograms}\dk2b\Ravenswatch with Buddy.lnk"
Type: files; Name: "{userprograms}\dk2b\Ravenswatch с Buddy.lnk"
Type: dirifempty; Name: "{userprograms}\dk2b"
; The shared host binary and user recordings stay untouched when a plugin is
; disabled. Remove only generated installation metadata and stale shortcuts.
; Clean both localized link names in case a user changes installer language.
Type: files; Name: "{group}\Ravenswatch with Buddy.lnk"
Type: files; Name: "{group}\Ravenswatch с Buddy.lnk"
Type: files; Name: "{app}\game.txt"; Components: not ravenswatch

[Icons]
Name: "{group}\Buddy"; Filename: "{app}\buddy.exe"; WorkingDir: "{app}"; Comment: "{cm:AppDescription}"; IconFilename: "{app}\buddy.exe"; AppUserModelID: "cy.hexor.dk2b"
Name: "{group}\{cm:RavenPlay}"; Filename: "{app}\buddy.exe"; Parameters: "play --launch"; WorkingDir: "{app}"; Components: ravenswatch
Name: "{autodesktop}\Buddy"; Filename: "{app}\buddy.exe"; WorkingDir: "{app}"; Comment: "{cm:AppDescription}"; IconFilename: "{app}\buddy.exe"; AppUserModelID: "cy.hexor.dk2b"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\buddy.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\buddy.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\dk2b.exe"; Flags: deletekey dontcreatekey
Root: HKCU; Subkey: "Software\Khronos\Vulkan\ImplicitLayers"; ValueType: none; ValueName: "{localappdata}\Doka\Doka2 Buddy\data\vulkan\dk2b-overlay.json"; Flags: dontcreatekey uninsdeletevalue

[UninstallDelete]
Type: files; Name: "{app}\plugins.txt"
Type: files; Name: "{app}\game.txt"

[Code]
var
  ComponentsPage: TInputOptionWizardPage;
  Paths: TInputDirWizardPage;

function GameDir(Param: String): String;
begin
  Result := RemoveBackslashUnlessRoot(Paths.Values[0]);
end;

function FindGame: String;
var
  SteamDir, Line, Folder, Candidate: String;
  Lines: TArrayOfString;
  I, LastQuote: Integer;
begin
  if not RegQueryStringValue(HKCU, 'Software\Valve\Steam', 'SteamPath', SteamDir) then
    SteamDir := ExpandConstant('{commonpf32}\Steam');
  StringChangeEx(SteamDir, '/', '\', True);
  Result := AddBackslash(SteamDir) + 'steamapps\common\Ravenswatch';
  if FileExists(Result + '\Ravenswatch.exe') then Exit;
  if not LoadStringsFromFile(AddBackslash(SteamDir) + 'steamapps\libraryfolders.vdf', Lines) then Exit;
  for I := 0 to GetArrayLength(Lines) - 1 do begin
    Line := Trim(Lines[I]);
    if CompareText(Copy(Line, 1, 6), '"path"') = 0 then begin
      Folder := Trim(Copy(Line, 7, Length(Line)));
      LastQuote := Length(Folder);
      if (LastQuote > 2) and (Copy(Folder, 1, 1) = '"') and (Copy(Folder, LastQuote, 1) = '"') then begin
        Folder := Copy(Folder, 2, LastQuote - 2);
        StringChangeEx(Folder, '\\', '\', True);
        Candidate := AddBackslash(Folder) + 'steamapps\common\Ravenswatch';
        if FileExists(Candidate + '\Ravenswatch.exe') then begin
          Result := Candidate;
          Exit;
        end;
      end;
    end;
  end;
end;

procedure InitializeWizard;
begin
  { Always present a dedicated checkbox page in interactive setup, even when
    Inno has already restored a previous install type. Silent /COMPONENTS and
    /TYPE options are still handled by Inno and never replaced by this UI. }
  ComponentsPage := CreateInputOptionPage(wpSelectComponents,
    CustomMessage('ComponentsTitle'), CustomMessage('ComponentsPrompt'),
    CustomMessage('ComponentsHint'), False, True);
  ComponentsPage.Add(CustomMessage('CompCore'));
  ComponentsPage.Add(CustomMessage('CompDota'));
  ComponentsPage.Add(CustomMessage('CompRaven'));
  ComponentsPage.Values[0] := True;
  ComponentsPage.CheckListBox.ItemEnabled[0] := False;
  WizardSelectComponents('buddy');

  Paths := CreateInputDirPage(ComponentsPage.ID, CustomMessage('RavenFolderTitle'),
    CustomMessage('RavenFolderPrompt'), CustomMessage('RavenFolderHint'), False, '');
  Paths.Add(CustomMessage('RavenFolderLabel'));
  Paths.Values[0] := ExpandConstant('{param:GAME}');
  if Paths.Values[0] = '' then begin
    Paths.Values[0] := GetPreviousData('GameFolder', '');
    if (Paths.Values[0] = '') or
       not FileExists(AddBackslash(Paths.Values[0]) + 'Ravenswatch.exe') then
      Paths.Values[0] := FindGame();
  end;
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  if WizardIsComponentSelected('ravenswatch') then
    SetPreviousData(PreviousDataKey, 'GameFolder', GameDir(''));
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = ComponentsPage.ID then begin
    { Re-entering this page (Back) also reflects the current selection. }
    ComponentsPage.Values[0] := True;
    ComponentsPage.Values[1] := WizardIsComponentSelected('dota2');
    ComponentsPage.Values[2] := WizardIsComponentSelected('ravenswatch');
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Selection: String;
begin
  Result := True;
  if (CurPageID = ComponentsPage.ID) and not WizardSilent then begin
    Selection := 'buddy';
    if ComponentsPage.Values[1] then Selection := Selection + ',dota2'
    else Selection := Selection + ',!dota2';
    if ComponentsPage.Values[2] then Selection := Selection + ',ravenswatch'
    else Selection := Selection + ',!ravenswatch';
    WizardSelectComponents(Selection);
  end;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectComponents) or
    ((PageID = ComponentsPage.ID) and WizardSilent) or
    ((PageID = Paths.ID) and not WizardIsComponentSelected('ravenswatch'));
end;

function ExecutableAvailable(const Name: String): Boolean;
var
  Existing: String;
  Stream: TFileStream;
begin
  Existing := AddBackslash(WizardDirValue) + Name;
  Result := True;
  if not FileExists(Existing) then Exit;
  try
    { Opening exclusively for read/write checks for a loaded or locked image.
      This does not truncate or write the existing file. }
    Stream := TFileStream.Create(Existing, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
  except
    Result := False;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  { Stop before writing anything, rather than let Setup skip a locked older
    executable and leave new component markers pointing at the old binary. }
  if not ExecutableAvailable('buddy.exe') or not ExecutableAvailable('dk2b.exe') then begin
    Result := CustomMessage('CloseBuddy');
    Exit;
  end;
  { Silent installs may not know the game folder yet; Buddy asks at runtime. }
  if WizardIsComponentSelected('ravenswatch') and not WizardSilent and
     not FileExists(AddBackslash(GameDir('')) + 'Ravenswatch.exe') then
    Result := CustomMessage('RavenFolderMissing');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Plugins: String;
begin
  if CurStep <> ssPostInstall then Exit;
  { IgnoreVersion is deliberate for RCs sharing the same numeric version.
    Never change component markers unless the exact embedded binary landed. }
  if CompareText(GetSHA256OfFile(ExpandConstant('{app}\buddy.exe')), '{#BuddySHA256}') <> 0 then
    RaiseException(CustomMessage('WrongBinary'));
  Plugins := '';
  if WizardIsComponentSelected('dota2') then Plugins := Plugins + 'dota2' + #13#10;
  if WizardIsComponentSelected('ravenswatch') then Plugins := Plugins + 'ravenswatch' + #13#10;
  if not SaveStringToFile(ExpandConstant('{app}\plugins.txt'), Plugins, False) then
    RaiseException(CustomMessage('SaveFailed'));
  if WizardIsComponentSelected('ravenswatch') and
     FileExists(AddBackslash(GameDir('')) + 'Ravenswatch.exe') then begin
    if not SaveStringToFile(ExpandConstant('{app}\game.txt'), Utf8Encode(GameDir('')), False) then
      RaiseException(CustomMessage('SaveFailed'));
  end;
end;
