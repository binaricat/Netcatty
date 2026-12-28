Unicode true
Name "Netcatty"
OutFile "..\..\dist\Netcatty-${VERSION}-win-x64.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Netcatty GPUI Preview"
SetCompressor /SOLID lzma
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NetcattyGPUI"
!include "windows-version.nsh"
Function .onInit
  !insertmacro RequireSupportedWindows
FunctionEnd
Section
  SetOutPath "$INSTDIR"
  File /r "..\..\stage\Netcatty\*"
  CreateShortcut "$SMPROGRAMS\Netcatty GPUI.lnk" "$INSTDIR\Netcatty.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${REGKEY}" "DisplayName" "Netcatty GPUI"
  WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd
Section "Uninstall"
  Delete "$SMPROGRAMS\Netcatty GPUI.lnk"
  Delete "$INSTDIR\Netcatty.exe"
  Delete "$INSTDIR\vcruntime140.dll"
  Delete "$INSTDIR\vcruntime140_1.dll"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\msvcp140_1.dll"
  Delete "$INSTDIR\msvcp140_2.dll"
  Delete "$INSTDIR\msvcp140_atomic_wait.dll"
  Delete "$INSTDIR\msvcp140_codecvt_ids.dll"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR\resources"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${REGKEY}"
SectionEnd
