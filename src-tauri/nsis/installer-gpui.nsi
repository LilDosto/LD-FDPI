; LD FDPI v2.0.0 — Tauri-compatible NSIS installer (Pure-Rust GPUI build).
; Preserves exact Tauri InstallDir, registry keys, hooks.nsh cleanup, and
; /P (passive) /UPDATE /R (relaunch) flags so Tauri v1.8.27 users upgrade
; seamlessly to GPUI v2.0.0 without duplicate Add/Remove Programs entries.

!ifndef VERSION
  !define VERSION "2.0.0"
!endif
!ifndef OUTFILE
  !define OUTFILE "LD-FDPI_2.0.0_x64-setup.exe"
!endif
!ifndef EXE_PATH
  !error "EXE_PATH must be passed via /DEXE_PATH=..."
!endif
!ifndef SIDECAR_PATH
  !error "SIDECAR_PATH must be passed via /DSIDECAR_PATH=..."
!endif
!ifndef WINTUN_PATH
  !error "WINTUN_PATH must be passed via /DWINTUN_PATH=..."
!endif
!ifndef LICENSES_DIR
  !error "LICENSES_DIR must be passed via /DLICENSES_DIR=..."
!endif
!ifndef ICON_PATH
  !error "ICON_PATH must be passed via /DICON_PATH=..."
!endif

!define PRODUCTNAME "LD FDPI"
!define MANUFACTURER "ldfdpi"
!define MAINBINARYNAME "ld-fdpi"
!define MANUPRODUCTKEY "Software\${MANUFACTURER}\${PRODUCTNAME}"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"

Unicode True
ManifestDPIAware true
RequestExecutionLevel admin
SetCompressor /SOLID lzma

Name "${PRODUCTNAME}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${PRODUCTNAME}"
InstallDirRegKey HKLM "${MANUPRODUCTKEY}" ""

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "hooks.nsh"

Var IsPassive
Var IsUpdate
Var ShouldRelaunch

!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${MAINBINARYNAME}.exe"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Turkish"
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  SetRegView 64
  SetShellVarContext all

  StrCpy $IsPassive "0"
  StrCpy $IsUpdate "0"
  StrCpy $ShouldRelaunch "0"

  ; Reuse previous Tauri/GPUI install path if registered.
  ReadRegStr $0 HKLM "${MANUPRODUCTKEY}" ""
  ${If} $0 != ""
    StrCpy $INSTDIR "$0"
  ${EndIf}

  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
    StrCpy $IsPassive "1"
    SetSilent silent
  ${EndIf}

  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $IsUpdate "1"
  ${EndIf}

  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
    StrCpy $ShouldRelaunch "1"
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "Main" SEC_MAIN
  SetRegView 64
  SetShellVarContext all

  !insertmacro NSIS_HOOK_PREINSTALL

  SetOutPath "$INSTDIR"

  ; Remove legacy Tauri WebView2 runtime shim if upgrading from v1.x.
  Delete "$INSTDIR\WebView2Loader.dll"

  File "/oname=${MAINBINARYNAME}.exe" "${EXE_PATH}"
  File "/oname=spoofdpi.exe" "${SIDECAR_PATH}"
  File "/oname=wintun.dll" "${WINTUN_PATH}"

  SetOutPath "$INSTDIR\licenses"
  File "${LICENSES_DIR}\*.*"

  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Start Menu & Desktop shortcuts
  CreateDirectory "$SMPROGRAMS\${PRODUCTNAME}"
  CreateShortCut "$SMPROGRAMS\${PRODUCTNAME}\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  CreateShortCut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"

  ; Exact Tauri registry layout (prevents duplicate Add/Remove Programs entries).
  WriteRegStr HKLM "${MANUPRODUCTKEY}" "" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${MAINBINARYNAME}.exe"
  WriteRegStr HKLM "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINSTKEY}" "EstimatedSize" "$0"
SectionEnd

Function .onInstSuccess
  ${If} $ShouldRelaunch == "1"
  ${OrIf} $IsUpdate == "1"
    Exec '"$INSTDIR\${MAINBINARYNAME}.exe"'
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all

  !insertmacro NSIS_HOOK_PREUNINSTALL

  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\spoofdpi.exe"
  Delete "$INSTDIR\wintun.dll"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\licenses"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${PRODUCTNAME}\${PRODUCTNAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCTNAME}"
  Delete "$DESKTOP\${PRODUCTNAME}.lnk"

  DeleteRegKey HKLM "${UNINSTKEY}"
  DeleteRegKey HKLM "${MANUPRODUCTKEY}"
SectionEnd
