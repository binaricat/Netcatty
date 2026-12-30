!include WinVer.nsh

; GPUI requires IDWriteFactory4, GetDpiForWindow and GetSystemMetricsForDpi.
!define NETCATTY_MIN_BUILD 14393
!macro RequireSupportedWindows
  ${IfNot} ${AtLeastBuild} ${NETCATTY_MIN_BUILD}
    MessageBox MB_OK|MB_ICONSTOP "Netcatty requires Windows 10 version 1607 (build ${NETCATTY_MIN_BUILD}) or later. Your existing installation and data have not been changed." /SD IDOK
    SetErrorLevel 1150 ; ERROR_OLD_WIN_VERSION
    Quit
  ${EndIf}
!macroend
