; Include at the end of [Files]. Build-WindowsInstaller.ps1 generates this file.
#define FrameworkHealthMarker GetEnv("LOTUS_FRAMEWORK_HEALTH_MARKER")
#if FrameworkHealthMarker == ""
  #error "Build this installer using Build-WindowsInstaller.ps1 to provide its health marker."
#endif
Source: "{#FrameworkHealthMarker}"; DestDir: "{app}"; Flags: ignoreversion
