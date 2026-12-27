[Setup]
AppId=PriceLens
AppName=PriceLens
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.22000
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\PriceLens
DisableProgramGroupPage=yes
AppMutex=Local\PriceLens.Instance
SetupIconFile=..\assets\pricelens.ico
UninstallDisplayIcon={app}\pricelens.exe
OutputDir=..\dist
OutputBaseFilename=PriceLens-{#AppVersion}-x64-Setup
WizardStyle=modern
SolidCompression=yes

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"

[Files]
Source: "..\target\x86_64-pc-windows-gnu\release\pricelens.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\tess\x64\tesseract50.dll"; DestDir: "{app}\ocr"; Flags: ignoreversion
Source: "..\target\tess\x64\leptonica-1.82.0.dll"; DestDir: "{app}\ocr"; Flags: ignoreversion
Source: "..\target\eng.traineddata"; DestDir: "{app}\ocr"; Flags: ignoreversion
Source: "..\target\rus.traineddata"; DestDir: "{app}\ocr"; Flags: ignoreversion
Source: "..\target\tesseract-license.txt"; DestDir: "{app}\ocr"; Flags: ignoreversion
Source: "..\target\leptonica-license.txt"; DestDir: "{app}\ocr"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\PriceLens"; Filename: "{app}\pricelens.exe"

[Run]
Filename: "{app}\pricelens.exe"; Description: "Запустить PriceLens"; Flags: nowait postinstall skipifsilent

[Code]
function RuntimeReady: Boolean;
var
  Version: Int64;
begin
  { Inno 6 runs 32-bit Pascal code. Check the native x64 DLLs, not SysWOW64. }
  Result := GetPackedVersion(ExpandConstant('{win}\Sysnative\msvcp140.dll'), Version)
    and (ComparePackedVersion(Version, PackVersionComponents(14, 44, 0, 0)) >= 0)
    and FileExists(ExpandConstant('{win}\Sysnative\vcruntime140.dll'))
    and FileExists(ExpandConstant('{win}\Sysnative\vcruntime140_1.dll'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if RuntimeReady then exit;
  Result := 'Установите Microsoft Visual C++ Redistributable x64 версии 14.44 или новее ' +
    'и повторите установку PriceLens. Скачать с сайта Microsoft: https://aka.ms/vc14/vc_redist.x64.exe';
  if not WizardSilent then
    if MsgBox('Для распознавания цен нужен Microsoft Visual C++ Redistributable x64.' + #13#10 +
      'Открыть ссылку Microsoft для скачивания компонента?', mbConfirmation, MB_YESNO) = IDYES then
      ShellExecAsOriginalUser('open', 'https://aka.ms/vc14/vc_redist.x64.exe', '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
begin
  if (Step = usUninstall) and RegQueryStringValue(HKCU, RunKey, 'PriceLens', Command)
    and (CompareText(Command, ExpandConstant('"{app}\pricelens.exe" --background')) = 0) then
    RegDeleteValue(HKCU, RunKey, 'PriceLens');
end;
