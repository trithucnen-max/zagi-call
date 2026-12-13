; Inno Setup 6 installer script for Zagi Call (Windows x64 user-level install — zero UAC required)
; Copyright (c) 2026 Basancorp. All rights reserved.
; Installed into %LOCALAPPDATA%\Programs\Zagi Call so the built-in Rust auto-updater can swap binaries
; seamlessly without Administrator elevation prompts.

#ifndef MyAppVersion
  #define MyAppVersion "1.1.1"
#endif

[Setup]
AppId={{8E94C33A-6D82-4B79-9F45-3B19D4E8A710}
AppName=Zagi Call
AppVersion={#MyAppVersion}
AppVerName=Zagi Call {#MyAppVersion}
AppPublisher=Basancorp
AppCopyright=Copyright (C) 2026 Basancorp
AppPublisherURL=https://github.com/trithucnen-max/zagi-call
AppSupportURL=https://github.com/trithucnen-max/zagi-call/issues
AppUpdatesURL=https://github.com/trithucnen-max/zagi-call/releases
DefaultDirName={autopf}\Zagi Call
DefaultGroupName=Zagi Call
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=ZagiCall-Setup-x64
SetupIconFile=..\..\assets\zagi-call.ico
UninstallDisplayIcon={app}\zagi-call.exe
UninstallDisplayName=Zagi Call
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\..\target\release\zagi-call.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\zagi-call.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\zagi-call.png"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\zagi-call-windows-x64\bin\ffmpeg.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "..\..\dist\zagi-call-windows-x64\bin\ffprobe.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "..\..\dist\zagi-call-windows-x64\bin\FFMPEG-LICENSE.txt"; DestDir: "{app}\bin"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Zagi Call"; Filename: "{app}\zagi-call.exe"; IconFilename: "{app}\zagi-call.ico"; AppUserModelID: "com.basancorp.zagicall"
Name: "{autodesktop}\Zagi Call"; Filename: "{app}\zagi-call.exe"; IconFilename: "{app}\zagi-call.ico"; AppUserModelID: "com.basancorp.zagicall"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\com.basancorp.zagicall"; ValueType: string; ValueName: "DisplayName"; ValueData: "Zagi Call"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\com.basancorp.zagicall"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\zagi-call.png"; Flags: uninsdeletekey

[Run]
Filename: "{app}\zagi-call.exe"; Description: "{cm:LaunchProgram,Zagi Call}"; Flags: nowait postinstall skipifsilent runasoriginaluser
