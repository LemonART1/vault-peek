; Per-user installer: no administrator rights, Start menu entry, optional
; "Open in Vault Peek" item in the Explorer context menu.
#define AppName "Vault Peek"
#define AppVersion "1.0.0"

[Setup]
AppId={{B7F0E0A4-4C3B-4D2E-9A63-5C1A7F2D9E11}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=LemonART1
AppPublisherURL=https://github.com/LemonART1/vault-peek
AppSupportURL=https://github.com/LemonART1/vault-peek/issues
DefaultDirName={autopf}\Vault Peek
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#Out}
OutputBaseFilename=VaultPeek-Setup-v1.0
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\VaultPeek.exe
LicenseFile=..\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=auto
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "contextmenu"; Description: "Add ""Open in Vault Peek"" to the Explorer right-click menu for 3D models and DDS textures"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\VaultPeek.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\VaultPeek.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.glb\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.glb\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.glb\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gltf\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gltf\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gltf\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.fbx\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.fbx\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.fbx\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.obj\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.obj\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.obj\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.stl\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.stl\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.stl\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ply\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ply\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ply\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.dds\shell\VaultPeek"; ValueType: string; ValueName: ""; ValueData: "Open in Vault Peek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.dds\shell\VaultPeek"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\VaultPeek.exe"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.dds\shell\VaultPeek\command"; ValueType: string; ValueName: ""; ValueData: """{app}\VaultPeek.exe"" ""%1"""; Tasks: contextmenu

[Run]
Filename: "{app}\VaultPeek.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
