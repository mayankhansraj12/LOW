; The LOW installer for Windows. Built by `cargo xtask windows`, which lays out the files
; and passes VERSION, VERSION4, STAGE and OUTFILE; see docs/app.md.
;
; It installs for the current user only (no administrator rights): the desktop app
; `low-app.exe` and the `low` command, a Start-menu shortcut, optionally the install
; folder on the user's PATH, and an uninstaller listed in Settings, Apps. Settings,
; sessions and models (%APPDATA%\low, %LOCALAPPDATA%\low) are the user's and stay when
; LOW is uninstalled.

Unicode true
ManifestDPIAware true

!ifndef VERSION
  !error "VERSION is not defined: build the installer with cargo xtask windows"
!endif
!ifndef VERSION4
  !error "VERSION4 is not defined: build the installer with cargo xtask windows"
!endif
!ifndef STAGE
  !error "STAGE is not defined: build the installer with cargo xtask windows"
!endif
!ifndef OUTFILE
  !error "OUTFILE is not defined: build the installer with cargo xtask windows"
!endif

!include "MUI2.nsh"
!include "WinMessages.nsh"

!define PRODUCT "LOW"
!define PUBLISHER "The LOW contributors"
!define APP_KEY "Software\LOW"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\LOW"
!define POWERSHELL "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"

Name "${PRODUCT}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\LOW"
InstallDirRegKey HKCU "${APP_KEY}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "${PRODUCT} ${VERSION}"

VIProductVersion "${VERSION4}"
VIFileVersion "${VERSION4}"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${PRODUCT} installer"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "${PUBLISHER}, MIT or Apache-2.0"

!define MUI_ICON "${STAGE}\low.ico"
!define MUI_UNICON "${STAGE}\low.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\low-app.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open LOW"

!insertmacro MUI_PAGE_LICENSE "${STAGE}\LICENSE.txt"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "LOW (required)" SecApp
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${STAGE}\low-app.exe"
  File "${STAGE}\low.exe"
  File "${STAGE}\low.ico"
  File "${STAGE}\LICENSE.txt"
  File "${STAGE}\path.ps1"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${APP_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\low.ico"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Start menu shortcut" SecShortcut
  CreateShortcut "$SMPROGRAMS\LOW.lnk" "$INSTDIR\low-app.exe" "" "$INSTDIR\low.ico" 0
SectionEnd

; Off unless chosen: the `low` command in new terminals.
Section /o "Add the low command to PATH" SecPath
  nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\path.ps1" -Dir "$INSTDIR"'
  Pop $0
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "The LOW app and the low command."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecShortcut} "LOW in the Start menu."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPath} "Run low from any new terminal. Only your own PATH changes."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ; Take the folder off PATH whether or not it was added: removing what is absent is a no-op.
  nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\path.ps1" -Dir "$INSTDIR" -Remove'
  Pop $0
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000

  Delete "$SMPROGRAMS\LOW.lnk"
  Delete "$INSTDIR\low-app.exe"
  Delete "$INSTDIR\low.exe"
  Delete "$INSTDIR\low.ico"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\path.ps1"
  Delete "$INSTDIR\uninstall.exe"
  ; What LOW's own update can leave behind (docs/updates.md): the old programs it moved
  ; aside while they ran (low.exe.old, low-app.exe.old), and a download or staging folder
  ; it did not finish with (.LOW-update-*).
  Delete "$INSTDIR\*.exe.old"
  FindFirst $0 $1 "$INSTDIR\.LOW-update-*"
  update_leftovers:
    StrCmp $1 "" update_leftovers_done
    RMDir /r "$INSTDIR\$1"
    Delete "$INSTDIR\$1"
    FindNext $0 $1
    Goto update_leftovers
  update_leftovers_done:
  FindClose $0
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${APP_KEY}"
SectionEnd
