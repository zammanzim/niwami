; Windows installer for Niwami built with Inno Setup 6.3 or newer:
;
;   iscc /DVersion=0.1.0 /DArch=x86_64 /DBinary=...\niwami.exe ^
;        /DOutputDir=dist packaging\windows\niwami.iss
;
; Arch matches the Rust target: x86_64 or aarch64. Installation uses the
; current user's Programs folder and does not need administrator rights.
; Updates close a running copy before replacing it.

#ifndef Version
  #error Version must be defined on the ISCC command line
#endif
#ifndef Arch
  #error Arch must be defined on the ISCC command line (x86_64 or aarch64)
#endif
#ifndef NumericVersion
  #define NumericVersion Version
#endif
#ifndef Binary
  #error Binary must be defined on the ISCC command line
#endif
#ifndef OutputDir
  #error OutputDir must be defined on the ISCC command line
#endif
#if Arch == "aarch64"
  #define InnoArch "arm64"
#else
  #define InnoArch "x64compatible"
#endif

#define AppName "Niwami"
#define AppExeName "niwami.exe"

[Setup]
; Never change: this is how Windows tells an update from a new program.
AppId={{31D2D92E-DCC2-45A2-A03A-A88B475DE987}
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher=Niwami
AppPublisherURL=https://github.com/zammanzim/niwami
AppSupportURL=https://github.com/zammanzim/niwami/issues
AppUpdatesURL=https://github.com/zammanzim/niwami/releases
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#InnoArch}
ArchitecturesInstallIn64BitMode={#InnoArch}
MinVersion=10.0
LicenseFile=..\..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename=niwami-v{#Version}-{#Arch}-pc-windows-msvc-setup
SetupIconFile=niwami.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
UninstallDisplayIcon={app}\{#AppExeName}
VersionInfoVersion={#NumericVersion}.0

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "{#Binary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"; AppUserModelID: "dev.niwami.desktop"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon; AppUserModelID: "dev.niwami.desktop"

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
function IsNiwamiRunning(): Boolean;
var
  ResultCode: Integer;
begin
  Result := Exec(
    ExpandConstant('{cmd}'),
    '/C tasklist /NH /FI "IMAGENAME eq {#AppExeName}" | find /I "{#AppExeName}" >nul',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  ) and (ResultCode = 0);
end;

procedure StopRunningNiwami(ExePath: String);
var
  ResultCode: Integer;
  Attempt: Integer;
begin
  if not IsNiwamiRunning() then
    Exit;

  if FileExists(ExePath) then
    Exec(ExePath, 'quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);

  for Attempt := 1 to 12 do
  begin
    if not IsNiwamiRunning() then
      Exit;
    Sleep(250);
  end;

  // Fallback if an older or hung copy did not respond to `niwami.exe quit`.
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/F /IM {#AppExeName}',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
  Sleep(300);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = wpReady then
    StopRunningNiwami(ExpandConstant('{app}\{#AppExeName}'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningNiwami(ExpandConstant('{app}\{#AppExeName}'));
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningNiwami(ExtractFilePath(ExpandConstant('{uninstallexe}')) + '{#AppExeName}');
  Result := True;
end;
