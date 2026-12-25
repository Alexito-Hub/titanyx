; Titanyx público. Solo descarga el firmware comprobado de Sony.
#define Ps3Url FileRead(FileOpen(SourcePath + "ps3.url.txt"))
#define Ps3Digest FileRead(FileOpen(SourcePath + "ps3.sha256"))
#ifndef EmulatorsDir
  #define EmulatorsDir "{userappdata}\Auralix\Titanyx\data\emulators"
#endif

[Tasks]
Name: "importbios"; Description: "Importar mis BIOS y módulos locales desde Titanyx-BIOS, PCSX2, RetroArch o shadPS4"; GroupDescription: "Archivos de sistema:"
Name: "ps3firmware"; Description: "Descargar el firmware oficial de PS3 desde Sony (206 MB) y verificar SHA-256"; GroupDescription: "Archivos de sistema:"; Check: MissingPs3Firmware

[Files]
Source: "{tmp}\PS3UPDAT.PUP"; DestDir: "{#EmulatorsDir}"; Tasks: ps3firmware; Flags: external onlyifdoesntexist uninsneveruninstall skipifsourcedoesntexist; Check: VerifiedPs3

[Code]
var
  FirmwarePage: TDownloadWizardPage;
  DownloadVerified: Boolean;

function MissingPs3Firmware: Boolean;
begin
  Result := not FileExists(ExpandConstant('{#EmulatorsDir}\PS3UPDAT.PUP')) and
    not FileExists(ExpandConstant('{#EmulatorsDir}\rpcs3\dev_flash\vsh\module\vsh.self'));
end;

function VerifiedPs3: Boolean;
begin
  Result := DownloadVerified and MissingPs3Firmware;
end;

procedure InitializeWizard;
begin
  FirmwarePage := CreateDownloadPage('Descargando el firmware de PS3',
    'Titanyx verificará el archivo de Sony antes de instalarlo.', nil);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID <> wpReady) or WizardSilent or not MissingPs3Firmware or
      not WizardIsTaskSelected('ps3firmware') then Exit;
  DownloadVerified := False;
  FirmwarePage.Clear;
  FirmwarePage.Add('{#Ps3Url}', 'PS3UPDAT.PUP', '{#Ps3Digest}');
  FirmwarePage.Show;
  try
    try
      FirmwarePage.Download;
      DownloadVerified := True;
    except
      Log('PS3: ' + GetExceptionMessage);
      if not FirmwarePage.AbortedByUser then
        MsgBox('No se pudo descargar o verificar el firmware de PS3. La instalación continuará. Puedes reintentar al abrir PS3 en Titanyx.', mbInformation, MB_OK);
    end;
  finally
    FirmwarePage.Hide;
  end;
end;
