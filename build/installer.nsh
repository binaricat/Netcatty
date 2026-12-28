!include "${__FILEDIR__}\..\scripts\packaging\windows-version.nsh"

; An existing Electron updater invokes quitAndInstall(false, true), then passes
; --updated --force-run. Complete an explicit in-app restart without leaving
; users in a setup wizard; ordinary interactive installs remain assisted.
!macro preInit
  ${if} ${isUpdated}
    ${andIf} ${isForceRun}
      SetSilent silent
  ${endIf}
  !ifndef BUILD_UNINSTALLER
    !insertmacro RequireSupportedWindows
  !endif
!macroend

!ifndef BUILD_UNINSTALLER
  Var /GLOBAL CreateDesktopShortcutPref
!endif

!macro customHeader
  !ifndef BUILD_UNINSTALLER
    !ifdef LANG_ENGLISH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_ENGLISH} "Create &desktop shortcut"
    !endif
    !ifdef LANG_SIMPCHINESE
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_SIMPCHINESE} "创建桌面快捷方式(&D)"
    !endif
    !ifdef LANG_TRADCHINESE
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_TRADCHINESE} "建立桌面捷徑(&D)"
    !endif
    !ifdef LANG_RUSSIAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_RUSSIAN} "Создать ярлык на &рабочем столе"
    !endif
    !ifdef LANG_JAPANESE
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_JAPANESE} "デスクトップにショートカットを作成する(&D)"
    !endif
    !ifdef LANG_KOREAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_KOREAN} "바탕 화면에 바로 가기 만들기(&D)"
    !endif
    !ifdef LANG_GERMAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_GERMAN} "&Desktopverknüpfung erstellen"
    !endif
    !ifdef LANG_FRENCH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_FRENCH} "Créer un raccourci sur le &bureau"
    !endif
    !ifdef LANG_SPANISHINTERNATIONAL
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_SPANISHINTERNATIONAL} "Crear acceso directo en el &escritorio"
    !endif
    !ifdef LANG_ITALIAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_ITALIAN} "Crea collegamento sul &desktop"
    !endif
    !ifdef LANG_DUTCH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_DUTCH} "&Bureaublad-snelkoppeling maken"
    !endif
    !ifdef LANG_DANISH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_DANISH} "Opret genvej på &skrivebordet"
    !endif
    !ifdef LANG_SWEDISH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_SWEDISH} "Skapa genväg på &skrivbordet"
    !endif
    !ifdef LANG_NORWEGIAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_NORWEGIAN} "Opprett snarvei på &skrivebordet"
    !endif
    !ifdef LANG_FINNISH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_FINNISH} "Luo pikakuvake &työpöydälle"
    !endif
    !ifdef LANG_PORTUGUESE
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_PORTUGUESE} "Criar atalho na &área de trabalho"
    !endif
    !ifdef LANG_PORTUGUESEBR
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_PORTUGUESEBR} "Criar atalho na &Área de Trabalho"
    !endif
    !ifdef LANG_POLISH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_POLISH} "Utwórz skrót na &pulpicie"
    !endif
    !ifdef LANG_UKRAINIAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_UKRAINIAN} "Створити ярлик на &робочому столі"
    !endif
    !ifdef LANG_CZECH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_CZECH} "Vytvořit zástupce na &ploše"
    !endif
    !ifdef LANG_SLOVAK
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_SLOVAK} "Vytvoriť odkaz na &ploche"
    !endif
    !ifdef LANG_HUNGARIAN
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_HUNGARIAN} "Parancsikon létrehozása az &asztalon"
    !endif
    !ifdef LANG_ARABIC
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_ARABIC} "إنشاء اختصار على سطح ال&مكتب"
    !endif
    !ifdef LANG_TURKISH
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_TURKISH} "&Masaüstü kısayolu oluştur"
    !endif
    !ifdef LANG_THAI
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_THAI} "สร้างทางลัดบน&เดสก์ท็อป"
    !endif
    !ifdef LANG_VIETNAMESE
      LangString CREATE_DESKTOP_SHORTCUT_TEXT ${LANG_VIETNAMESE} "Tạo lối tắt trên &màn hình nền"
    !endif

    ; Determine whether the desktop shortcut should be checked/created.
    ; Must run before uninstallOldVersion deletes the old registry key or shortcut.
    Function CaptureDesktopShortcutState
      ${if} ${isNoDesktopShortcut}
        StrCpy $CreateDesktopShortcutPref "false"
        Return
      ${endif}

      !insertmacro setLinkVars

      ReadRegStr $0 SHCTX "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut
      ${if} $0 == "false"
        ${if} ${FileExists} "$newDesktopLink"
        ${orIf} ${FileExists} "$oldDesktopLink"
          StrCpy $CreateDesktopShortcutPref "true"
        ${else}
          StrCpy $CreateDesktopShortcutPref "false"
        ${endif}
        Return
      ${endif}

      ReadRegStr $1 SHCTX "${INSTALL_REGISTRY_KEY}" InstallLocation
      ${if} $1 != ""
        ; Existing install: only preserve the shortcut if it still exists on the desktop.
        ${if} ${FileExists} "$newDesktopLink"
        ${orIf} ${FileExists} "$oldDesktopLink"
          StrCpy $CreateDesktopShortcutPref "true"
        ${else}
          StrCpy $CreateDesktopShortcutPref "false"
        ${endif}
        Return
      ${endif}

      ; Migrating from per-user to all-users: inspect the previous per-user desktop shortcut.
      ${if} $installMode == "all"
        ReadRegStr $2 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
        ${if} $2 != ""
          ReadRegStr $3 HKCU "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut
          SetShellVarContext current
          !insertmacro setLinkVars
          ${if} ${FileExists} "$newDesktopLink"
          ${orIf} ${FileExists} "$oldDesktopLink"
            StrCpy $CreateDesktopShortcutPref "true"
          ${elseif} $3 == "false"
            StrCpy $CreateDesktopShortcutPref "false"
          ${else}
            StrCpy $CreateDesktopShortcutPref "false"
          ${endif}
          SetShellVarContext all
          !insertmacro setLinkVars
          Return
        ${endif}
      ${endif}

      ; Fresh installation: default to creating the desktop shortcut (user can uncheck on finish page).
      StrCpy $CreateDesktopShortcutPref "true"
    FunctionEnd

    Function InstFilesShowCaptureDesktopShortcut
      Call CaptureDesktopShortcutState
    FunctionEnd
  !endif
!macroend

!macro ensureDesktopShortcut
  ${if} $appExe == ""
    StrCpy $appExe "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
  ${endif}
  ${if} $newDesktopLink == ""
    StrCpy $newDesktopLink "$DESKTOP\${SHORTCUT_NAME}.lnk"
  ${endif}

  ${if} $oldDesktopLink != ""
  ${andIf} $oldDesktopLink != $newDesktopLink
  ${andIf} ${FileExists} "$oldDesktopLink"
    Rename "$oldDesktopLink" "$newDesktopLink"
    WinShell::UninstShortcut "$oldDesktopLink"
  ${endif}

  ; #4672: Always rewrite the .lnk from the newly installed $appExe so in-app
  ; updates do not leave an existing desktop shortcut with a stale/blank icon.
  CreateShortCut "$newDesktopLink" "$appExe" "" "$appExe" 0 "" "" "${APP_DESCRIPTION}"
  ClearErrors
  WinShell::SetLnkAUMI "$newDesktopLink" "${APP_ID}"
  System::Call 'Shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$newDesktopLink", i 0)'
  System::Call 'Shell32::SHChangeNotify(i 0x8000000, i 0, i 0, i 0)'
!macroend

!macro removeDesktopShortcut
  ${if} $newDesktopLink == ""
    StrCpy $newDesktopLink "$DESKTOP\${SHORTCUT_NAME}.lnk"
  ${endif}

  ${if} ${FileExists} "$newDesktopLink"
    WinShell::UninstShortcut "$newDesktopLink"
    Delete "$newDesktopLink"
    System::Call 'Shell32::SHChangeNotify(i 0x8000000, i 0, i 0, i 0)'
  ${endif}
  ${if} $oldDesktopLink != ""
  ${andIf} $oldDesktopLink != $newDesktopLink
  ${andIf} ${FileExists} "$oldDesktopLink"
    WinShell::UninstShortcut "$oldDesktopLink"
    Delete "$oldDesktopLink"
    System::Call 'Shell32::SHChangeNotify(i 0x8000000, i 0, i 0, i 0)'
  ${endif}
!macroend

!macro customPageAfterChangeDir
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW InstFilesShowCaptureDesktopShortcut
!macroend

!macro customFinishPage
  !ifndef HIDE_RUN_AFTER_FINISH
    Function StartApp
      ${if} ${isUpdated}
        StrCpy $1 "--updated"
      ${else}
        StrCpy $1 ""
      ${endif}
      ${StdUtils.ExecShellAsUser} $0 "$launchLink" "open" "$1"
    FunctionEnd

    !define MUI_FINISHPAGE_RUN
    !define MUI_FINISHPAGE_RUN_FUNCTION "StartApp"
  !endif

  !define MUI_FINISHPAGE_SHOWREADME ""
  !define MUI_FINISHPAGE_SHOWREADME_TEXT "$(CREATE_DESKTOP_SHORTCUT_TEXT)"
  !define MUI_FINISHPAGE_SHOWREADME_FUNCTION "FinishDesktopShortcutNoop"
  !define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishPageShow
  !define MUI_PAGE_CUSTOMFUNCTION_LEAVE FinishPageLeave
  !insertmacro MUI_PAGE_FINISH

  Function FinishPageShow
    !ifndef MUI_FINISHPAGE_NOREBOOTSUPPORT
      ${ifNot} ${RebootFlag}
    !endif
    ${if} $CreateDesktopShortcutPref == "true"
      SendMessage $mui.FinishPage.ShowReadme ${BM_SETCHECK} ${BST_CHECKED} 0
    ${else}
      SendMessage $mui.FinishPage.ShowReadme ${BM_SETCHECK} ${BST_UNCHECKED} 0
    ${endif}
    !ifndef MUI_FINISHPAGE_NOREBOOTSUPPORT
      ${endif}
    !endif
  FunctionEnd

  Function FinishPageLeave
    !ifndef MUI_FINISHPAGE_NOREBOOTSUPPORT
      ${if} ${RebootFlag}
        ${if} $CreateDesktopShortcutPref == "true"
          !insertmacro ensureDesktopShortcut
          WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut "true"
        ${else}
          !insertmacro removeDesktopShortcut
          WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut "false"
        ${endif}
        Return
      ${endif}
    !endif

    SendMessage $mui.FinishPage.ShowReadme ${BM_GETCHECK} 0 0 $0
    ${if} $0 = ${BST_CHECKED}
      StrCpy $CreateDesktopShortcutPref "true"
      !insertmacro ensureDesktopShortcut
      WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut "true"
    ${else}
      StrCpy $CreateDesktopShortcutPref "false"
      !insertmacro removeDesktopShortcut
      WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut "false"
    ${endif}
  FunctionEnd

  Function FinishDesktopShortcutNoop
  FunctionEnd
!macroend

!macro customInit
  ; Use electron-builder's scoped running-app handling; do not kill every
  ; process with this image name across the machine.
  Call CaptureDesktopShortcutState
!macroend

!macro customInstall
  WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" CreateDesktopShortcut "$CreateDesktopShortcutPref"
  ${if} ${Silent}
  ${andIf} $CreateDesktopShortcutPref == "true"
  ${andIfNot} ${isNoDesktopShortcut}
    !insertmacro ensureDesktopShortcut
  ${endif}

  ; Open a selected folder in a new Netcatty local terminal.
  ; Args go after `--` so Electron/Chromium does not swallow them. Use
  ; `--open-terminal-path="%1."` so paths with spaces stay one token and drive
  ; roots (`C:\`) do not break Windows quote parsing.
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Netcatty" "MUIVerb" "Open in Netcatty"
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Netcatty" "Icon" "$INSTDIR\${APP_EXECUTABLE_FILENAME},0"
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Netcatty\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" -- --open-terminal-path="%1."'

  ; Open the directory currently displayed by Explorer.
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Netcatty" "MUIVerb" "Open in Netcatty"
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Netcatty" "Icon" "$INSTDIR\${APP_EXECUTABLE_FILENAME},0"
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Netcatty\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" -- --open-terminal-path="%V."'

  ; #4204: Windows Default Apps requires Capabilities/RegisteredApplications
  ; to list URL handlers; Electron's bare scheme keys are not sufficient.
  WriteRegStr SHCTX "Software\Classes\Netcatty.SSH" "" "URL:ssh Protocol"
  WriteRegStr SHCTX "Software\Classes\Netcatty.SSH" "URL Protocol" ""
  WriteRegStr SHCTX "Software\Classes\Netcatty.SSH\DefaultIcon" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}",0'
  WriteRegStr SHCTX "Software\Classes\Netcatty.SSH\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'

  WriteRegStr SHCTX "Software\Classes\Netcatty.Telnet" "" "URL:telnet Protocol"
  WriteRegStr SHCTX "Software\Classes\Netcatty.Telnet" "URL Protocol" ""
  WriteRegStr SHCTX "Software\Classes\Netcatty.Telnet\DefaultIcon" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}",0'
  WriteRegStr SHCTX "Software\Classes\Netcatty.Telnet\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'

  WriteRegStr SHCTX "Software\Classes\Netcatty.JMS" "" "URL:jms Protocol"
  WriteRegStr SHCTX "Software\Classes\Netcatty.JMS" "URL Protocol" ""
  WriteRegStr SHCTX "Software\Classes\Netcatty.JMS\DefaultIcon" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}",0'
  WriteRegStr SHCTX "Software\Classes\Netcatty.JMS\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'

  WriteRegStr SHCTX "Software\Netcatty\Capabilities" "ApplicationName" "Netcatty"
  WriteRegStr SHCTX "Software\Netcatty\Capabilities" "ApplicationDescription" "Open SSH, Telnet and JMS links in Netcatty."
  WriteRegStr SHCTX "Software\Netcatty\Capabilities" "ApplicationIcon" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}",0'
  WriteRegStr SHCTX "Software\Netcatty\Capabilities\URLAssociations" "ssh" "Netcatty.SSH"
  WriteRegStr SHCTX "Software\Netcatty\Capabilities\URLAssociations" "telnet" "Netcatty.Telnet"
  WriteRegStr SHCTX "Software\Netcatty\Capabilities\URLAssociations" "jms" "Netcatty.JMS"
  WriteRegStr SHCTX "Software\RegisteredApplications" "Netcatty" "Software\Netcatty\Capabilities"
!macroend

!macro customUnInstall
  ; DO_NOT_CREATE_DESKTOP_SHORTCUT is set so electron-builder never auto-creates
  ; the desktop shortcut; remove an existing shortcut here on real uninstall.
  ${ifNot} ${isKeepShortcuts}
    WinShell::UninstShortcut "$oldDesktopLink"
    Delete "$oldDesktopLink"
  ${endif}

  DeleteRegKey SHCTX "Software\Classes\Directory\shell\Netcatty"
  DeleteRegKey SHCTX "Software\Classes\Directory\Background\shell\Netcatty"
  DeleteRegKey SHCTX "Software\Classes\Netcatty.SSH"
  DeleteRegKey SHCTX "Software\Classes\Netcatty.Telnet"
  DeleteRegKey SHCTX "Software\Classes\Netcatty.JMS"
  DeleteRegKey SHCTX "Software\Netcatty\Capabilities"
  DeleteRegValue SHCTX "Software\RegisteredApplications" "Netcatty"
!macroend
