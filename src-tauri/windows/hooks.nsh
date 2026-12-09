; Asset Atlas was called "Fab Multi-Downloader" before v0.3.0. Its installer used the old name, so
; installing Asset Atlas over it would leave both side by side. Remove the old copy first, silently:
; a silent uninstall keeps the user's settings, caches and saved sign-in.

Var OldDesktopShortcut ; 1 when the old install had a desktop shortcut

!macro NSIS_HOOK_PREINSTALL
  Push $R0
  Push $R1
  StrCpy $OldDesktopShortcut 0
  ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Fab Multi-Downloader" "InstallLocation"
  ${If} $R0 != ""
    StrCpy $R1 $R0 1
    ${If} $R1 == '"'
      StrCpy $R0 $R0 -1 1
    ${EndIf}
    ${If} ${FileExists} "$R0\uninstall.exe"
      ${If} ${FileExists} "$DESKTOP\Fab Multi-Downloader.lnk"
        StrCpy $OldDesktopShortcut 1
      ${EndIf}
      DetailPrint "Removing the old Fab Multi-Downloader install"
      ; _?= runs the uninstaller in place so ExecWait really waits for it (and it doesn't delete itself)
      ExecWait '"$R0\uninstall.exe" /S _?=$R0' $R1
      ${If} $R1 = 0
        Delete "$R0\uninstall.exe"
        RMDir "$R0"
      ${Else}
        DetailPrint "The old Fab Multi-Downloader could not be removed (code $R1); uninstall it from Settings"
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $R1
  Pop $R0
!macroend

; The in-app updater installs in update mode, which never creates shortcuts, while removing the old
; install above deleted its shortcuts. Make sure the Start-menu shortcut exists (this also restores it
; for anyone who updated to 0.3.0), and bring back the desktop one only if the old install had one.
!macro NSIS_HOOK_POSTINSTALL
  ${If} $NoShortcutMode <> 1
    ${IfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${AndIfNot} ${FileExists} "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
      CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}
    ${If} $OldDesktopShortcut = 1
    ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
      CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
    ${EndIf}
  ${EndIf}
!macroend
