; Instalador oficial de Titanyx para Windows x64 (Inno Setup 6)
; Compilar mediante: .\scripts\build-release.ps1

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\Titanyx-win64"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{8C9E5A3F-2C9E-4A3F-9D6B-2A7716E4C9A1}
AppName=Titanyx
AppVersion={#MyAppVersion}
#ifdef PersonalSetup
AppVerName=Titanyx {#MyAppVersion} (personal, con BIOS y firmware)
#else
AppVerName=Titanyx {#MyAppVersion}
#endif
AppPublisher=Auralix
DefaultDirName={autopf}\Titanyx
DefaultGroupName=Titanyx
AllowNoIcons=yes
PrivilegesRequired=lowest
#ifndef PersonalSetup
PrivilegesRequiredOverridesAllowed=dialog
#endif
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
OutputDir={#OutputDir}
#ifdef PersonalSetup
OutputBaseFilename=Titanyx-Personal-{#MyAppVersion}
#else
OutputBaseFilename=Titanyx-Setup-{#MyAppVersion}
#endif
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\titanyx.exe
SetupIconFile=..\assets\brand\generated\titanyx.ico
CloseApplications=yes
CloseApplicationsFilter=titanyx.exe
RestartApplications=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Crear un acceso directo en el Escritorio"; GroupDescription: "Accesos directos:"
Name: "associateplugin"; Description: "Asociar paquetes .titanyx-plugin y .auralix-plugin con Titanyx (instalar con doble clic)"; GroupDescription: "Integración con Windows:"

[Files]
Source: "{#StageDir}\titanyx.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Titanyx"; Filename: "{app}\titanyx.exe"
Name: "{autoprograms}\Desinstalar Titanyx"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Titanyx"; Filename: "{app}\titanyx.exe"; Tasks: desktopicon

[Registry]
; HKA usa HKCU en instalación por usuario y HKLM en instalación para todos.
Root: HKA; Subkey: "Software\Classes\.titanyx-plugin"; ValueType: string; ValueName: ""; ValueData: "Titanyx.PluginPackage"; Flags: uninsdeletevalue; Tasks: associateplugin
Root: HKA; Subkey: "Software\Classes\.auralix-plugin"; ValueType: string; ValueName: ""; ValueData: "Titanyx.PluginPackage"; Flags: uninsdeletevalue; Tasks: associateplugin
Root: HKA; Subkey: "Software\Classes\Titanyx.PluginPackage"; ValueType: string; ValueName: ""; ValueData: "Paquete de plugin de Titanyx"; Flags: uninsdeletekey; Tasks: associateplugin
Root: HKA; Subkey: "Software\Classes\Titanyx.PluginPackage\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\titanyx.exe,0"; Tasks: associateplugin
Root: HKA; Subkey: "Software\Classes\Titanyx.PluginPackage\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\titanyx.exe"" ""%1"""; Tasks: associateplugin

[Run]
#ifndef PersonalSetup
Filename: "{app}\titanyx.exe"; Parameters: "--import-system-files ""{src}\Titanyx-BIOS"""; Tasks: importbios; StatusMsg: "Importando archivos de sistema del usuario…"; Flags: runasoriginaluser waituntilterminated skipifsilent
#endif
Filename: "{app}\titanyx.exe"; Description: "Abrir Titanyx al finalizar"; Flags: nowait postinstall skipifsilent
Filename: "{app}\titanyx.exe"; Flags: nowait skipifnotsilent

#ifdef PersonalSetup
#include "personal.iss"
#else
#include "firmware.iss"
#endif
