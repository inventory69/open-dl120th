; Setup for Windows (NSIS): the program, its entry in the start menu and the
; driver package for the logger. build.sh calls it with VERSION and FILES.

Unicode true
SetCompressor /SOLID lzma
; larger than one .exe, so that the second, nearly equal one takes no space
SetCompressorDictSize 32
RequestExecutionLevel admin
ManifestDPIAware true

!include MUI2.nsh
!include x64.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\dl120th"

Name "Datenlogger"
OutFile "${FILES}\dl120th-${VERSION}-setup.exe"
InstallDir "$PROGRAMFILES64\dl120th"
BrandingText "dl120th ${VERSION}"

!define MUI_ICON "${FILES}\dl120th.ico"
!define MUI_UNICON "${FILES}\dl120th.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${FILES}\setup.bmp"
!define MUI_FINISHPAGE_TITLE "Der Datenlogger ist eingerichtet"
!define MUI_FINISHPAGE_TEXT "Das Programm steht im Startmenü unter „Datenlogger“. Der Logger kann an jeden USB-Anschluss gesteckt werden."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Datenlogger jetzt öffnen"
!define MUI_FINISHPAGE_RUN_FUNCTION openWindow
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE German

; through the Explorer, so that it runs without the administrator rights of the setup
Function openWindow
    Exec '"$WINDIR\explorer.exe" "$SMPROGRAMS\Datenlogger.lnk"'
FunctionEnd

; $0 is "0" if it worked. The setup is a 32-bit program, Sysnative leads it to
; the 64-bit PowerShell, which finds pnputil.
!macro driver ARGUMENTS
    nsExec::ExecToLog '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\driver.ps1" ${ARGUMENTS}'
    Pop $0
!macroend

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_ICONSTOP "Das Programm braucht ein 64-Bit-Windows."
        Abort
    ${EndIf}
    SetShellVarContext all
    SetRegView 64
FunctionEnd

Function un.onInit
    SetShellVarContext all
    SetRegView 64
FunctionEnd

Section
    SetOutPath "$INSTDIR"
    File "${FILES}\Datenlogger.exe"
    File "${FILES}\dl120th.exe"
    File "${FILES}\dl120th.inf"
    File "${FILES}\driver.ps1"
    WriteUninstaller "$INSTDIR\uninstall.exe"
    CreateShortcut "$SMPROGRAMS\Datenlogger.lnk" "$INSTDIR\Datenlogger.exe"

    WriteRegStr HKLM "${UNINSTALL}" DisplayName "Datenlogger"
    WriteRegStr HKLM "${UNINSTALL}" DisplayVersion "${VERSION}"
    WriteRegStr HKLM "${UNINSTALL}" DisplayIcon "$INSTDIR\Datenlogger.exe"
    WriteRegStr HKLM "${UNINSTALL}" InstallLocation "$INSTDIR"
    WriteRegStr HKLM "${UNINSTALL}" UninstallString '"$INSTDIR\uninstall.exe"'
    WriteRegDWORD HKLM "${UNINSTALL}" NoModify 1
    WriteRegDWORD HKLM "${UNINSTALL}" NoRepair 1

    DetailPrint "Treiber für den Logger wird eingerichtet …"
    !insertmacro driver ""
    ${If} $0 != 0
        SetDetailsView show
        SetErrorLevel 1
        MessageBox MB_ICONEXCLAMATION "Der Treiber für den Logger ließ sich nicht einrichten. Gespeicherte Messungen lassen sich ansehen, der Logger aber nicht auslesen. Der Grund steht unter „Details“." /SD IDOK
    ${EndIf}
SectionEnd

; the measurements in the documents folder stay
Section Uninstall
    !insertmacro driver "-Remove"
    Delete "$SMPROGRAMS\Datenlogger.lnk"
    Delete "$INSTDIR\Datenlogger.exe"
    Delete "$INSTDIR\dl120th.exe"
    Delete "$INSTDIR\dl120th.inf"
    Delete "$INSTDIR\driver.ps1"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegKey HKLM "${UNINSTALL}"
SectionEnd
