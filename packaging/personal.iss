; Solo para la compilación local. Nunca incluir carpetas enteras de usuario.
#ifndef PersonalRoot
  #define PersonalRoot "{userappdata}\Auralix\Titanyx\data"
#endif
#ifndef ShadModules
  #define ShadModules "{userappdata}\shadPS4\sys_modules"
#endif

[Files]
Source: "{#PrivatePs2Bios}"; DestDir: "{#PersonalRoot}\emulators\pcsx2\bios"; Flags: onlyifdoesntexist uninsneveruninstall; Check: NeedsPs2Bios
Source: "{#PrivatePs3Pup}"; DestDir: "{#PersonalRoot}\emulators"; DestName: "PS3UPDAT.PUP"; Flags: onlyifdoesntexist uninsneveruninstall nocompression; Check: NeedsPs3Firmware
; Solo los ficheros de BIOS seleccionados al preparar el instalador personal.
Source: "{#StageDir}\system\*"; DestDir: "{#PersonalRoot}\system"; Flags: onlyifdoesntexist uninsneveruninstall skipifsourcedoesntexist
Source: "{#StageDir}\system\neogeo.zip"; DestDir: "{#PersonalRoot}\system\fbneo"; Flags: onlyifdoesntexist uninsneveruninstall skipifsourcedoesntexist
Source: "{#StageDir}\system\neogeo.zip"; DestDir: "{#PersonalRoot}\system\mame"; Flags: onlyifdoesntexist uninsneveruninstall skipifsourcedoesntexist
Source: "{#StageDir}\system\neogeo.zip"; DestDir: "{#PersonalRoot}\games\arcade"; Flags: onlyifdoesntexist uninsneveruninstall skipifsourcedoesntexist
; PS4 usa módulos propios. Se leen al instalar, incluso si llegaron después de compilar.
#define ModuleDest PersonalRoot + "\emulators\shadPS4\sys_modules"
Source: "{#ShadModules}\*.sprx"; DestDir: "{#ModuleDest}"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall
Source: "{src}\Titanyx-PS4\sys_modules\*.sprx"; DestDir: "{#ModuleDest}"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall

[Code]
// Mantener el mismo criterio que titanyx_launcher::ps2::is_bios_candidate.
function HasPs2Bios(Dir: String): Boolean;
var
  Entry: TFindRec;
  Ext: String;
begin
  Result := False;
  if FindFirst(Dir + '\*', Entry) then
  try
    repeat
      Ext := Lowercase(ExtractFileExt(Entry.Name));
      if ((Entry.Attributes and FILE_ATTRIBUTE_DIRECTORY) = 0) and
         (Entry.SizeHigh = 0) and (Entry.SizeLow >= 4194304) and
         (Entry.SizeLow <= 8388608) and
         (Ext <> '.nvm') and (Ext <> '.mec') and (Ext <> '.rom1') and
         (Ext <> '.rom2') and (Ext <> '.erom') and (Ext <> '.diff') and
         (Ext <> '.ini') and (Ext <> '.txt') then
      begin
        Result := True;
        Exit;
      end;
    until not FindNext(Entry);
  finally
    FindClose(Entry);
  end;
end;

function NeedsPs2Bios: Boolean;
begin
  Result := not HasPs2Bios(ExpandConstant('{#PersonalRoot}\emulators\pcsx2\bios'));
end;

function NeedsPs3Firmware: Boolean;
begin
  Result := not FileExists(ExpandConstant('{#PersonalRoot}\emulators\rpcs3\dev_flash\vsh\module\vsh.self'));
end;
