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
!include WinVer.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\dl120th"

Name "$(NAME)"
OutFile "${FILES}\open-dl120th-${VERSION}-setup.exe"
InstallDir "$PROGRAMFILES64\dl120th"
BrandingText "open-dl120th ${VERSION}"

!define MUI_ICON "${FILES}\dl120th.ico"
!define MUI_UNICON "${FILES}\dl120th.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${FILES}\setup.bmp"
!define MUI_FINISHPAGE_TITLE "$(DONE_TITLE)"
!define MUI_FINISHPAGE_TEXT "$(DONE_TEXT)"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "$(RUN_TEXT)"
!define MUI_FINISHPAGE_RUN_FUNCTION openWindow
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; Windows picks its own language, English where that is not German
!insertmacro MUI_LANGUAGE English
!insertmacro MUI_LANGUAGE German

LangString NAME ${LANG_ENGLISH} "Data Logger"
LangString NAME ${LANG_GERMAN} "Datenlogger"
LangString DONE_TITLE ${LANG_ENGLISH} "Data Logger is set up"
LangString DONE_TITLE ${LANG_GERMAN} "Der Datenlogger ist eingerichtet"
LangString DONE_TEXT ${LANG_ENGLISH} "The program is in the start menu as “Data Logger”. The logger can be plugged into any USB port."
LangString DONE_TEXT ${LANG_GERMAN} "Das Programm steht im Startmenü unter „Datenlogger“. Der Logger kann an jeden USB-Anschluss gesteckt werden."
LangString RUN_TEXT ${LANG_ENGLISH} "Open Data Logger now"
LangString RUN_TEXT ${LANG_GERMAN} "Datenlogger jetzt öffnen"
LangString UNFIT ${LANG_ENGLISH} "The program needs a 64-bit Windows 10 or 11 on an Intel or AMD processor."
LangString UNFIT ${LANG_GERMAN} "Das Programm braucht Windows 10 oder 11 mit 64 Bit auf einem Prozessor von Intel oder AMD."
LangString BLOCKED ${LANG_ENGLISH} "Windows does not let the program run on this computer, so nothing was installed.$\r$\n$\r$\nThe usual reason is Smart App Control, which stops unsigned programs that Microsoft does not know yet; this one is not signed. It can help to run this setup again in a few minutes. Otherwise the program only runs with Smart App Control turned off: it knows no exception for a single program. It is found in Windows Security under “App & browser control”.$\r$\n$\r$\nAnother virus scanner can be the reason too."
LangString BLOCKED ${LANG_GERMAN} "Windows lässt das Programm auf diesem Computer nicht starten, deshalb wurde nichts installiert.$\r$\n$\r$\nMeist liegt das an Smart App Control: Es hält unsignierte Programme auf, die Microsoft noch nicht kennt, und dieses ist nicht signiert. Es kann helfen, dieses Setup in einigen Minuten noch einmal zu starten. Sonst läuft das Programm nur, wenn Smart App Control ausgeschaltet ist: Eine Ausnahme für ein einzelnes Programm kennt es nicht. Zu finden ist es in „Windows-Sicherheit“ unter „App- und Browsersteuerung“.$\r$\n$\r$\nAuch ein anderer Virenscanner kann der Grund sein."
LangString DRIVER ${LANG_ENGLISH} "Setting up the driver for the logger …"
LangString DRIVER ${LANG_GERMAN} "Treiber für den Logger wird eingerichtet …"
LangString NO_DRIVER ${LANG_ENGLISH} "The driver for the logger could not be set up. Saved measurements can be looked at, but the logger cannot be read. The reason is under “Show details”."
LangString NO_DRIVER ${LANG_GERMAN} "Der Treiber für den Logger ließ sich nicht einrichten. Gespeicherte Messungen lassen sich ansehen, der Logger aber nicht auslesen. Der Grund steht unter „Details“."
LangString STILL_OPEN ${LANG_ENGLISH} "Data Logger is still open. Please close it, then click Retry."
LangString STILL_OPEN ${LANG_GERMAN} "Der Datenlogger ist noch geöffnet. Bitte das Programm schließen und dann auf „Wiederholen“ klicken."

; through the Explorer, so that it runs without the administrator rights of the setup
Function openWindow
    Exec '"$WINDIR\explorer.exe" "$SMPROGRAMS\$(NAME).lnk"'
FunctionEnd

; $0 is "0" if it worked. The setup is a 32-bit program, Sysnative leads it to
; the 64-bit PowerShell, which finds pnputil.
!macro driver ARGUMENTS
    nsExec::ExecToLog '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\driver.ps1" ${ARGUMENTS}'
    Pop $0
!macroend

; Windows cannot delete a program that is running: ask to close it, or stop
; before anything has changed (also when silent)
!macro closed FILE
    ClearErrors
    Delete "${FILE}"
    ${While} ${Errors}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(STILL_OPEN)" /SD IDCANCEL IDRETRY +2
        Abort
        Delete "${FILE}"
    ${EndWhile}
!macroend

; Windows can refuse to run a program it does not know, and the setup would not notice. Tried
; before anything is changed, with a word that only prints the usage, which exits with 2.
!macro runs FILE
    File "/oname=$PLUGINSDIR\${FILE}" "${FILES}\${FILE}"
    nsExec::Exec '"$PLUGINSDIR\${FILE}" help'
    Pop $0
    ${If} $0 != 2
        MessageBox MB_ICONSTOP "$(BLOCKED)" /SD IDOK
        Abort
    ${EndIf}
!macroend

Function .onInit
    ${IfNot} ${IsNativeAMD64}
    ${OrIfNot} ${AtLeastWin10}
        MessageBox MB_ICONSTOP "$(UNFIT)" /SD IDOK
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
    InitPluginsDir
    !insertmacro runs "dl120th.exe"
    !insertmacro runs "open-dl120th.exe"
    ; the window's program up to 0.3.0 first
    !insertmacro closed "$INSTDIR\Datenlogger.exe"
    !insertmacro closed "$INSTDIR\open-dl120th.exe"
    !insertmacro closed "$INSTDIR\dl120th.exe"
    SetOutPath "$INSTDIR"
    File "${FILES}\open-dl120th.exe"
    File "${FILES}\dl120th.exe"
    File "${FILES}\dl120th.inf"
    File "${FILES}\driver.ps1"
    File "${FILES}\LICENSE-MIT"
    File "${FILES}\LICENSE-APACHE"
    File "${FILES}\THIRD-PARTY-LICENSES.txt"
    WriteUninstaller "$INSTDIR\uninstall.exe"
    ; one entry, also over a setup that ran in the other language
    Delete "$SMPROGRAMS\Datenlogger.lnk"
    Delete "$SMPROGRAMS\Data Logger.lnk"
    CreateShortcut "$SMPROGRAMS\$(NAME).lnk" "$INSTDIR\open-dl120th.exe"

    WriteRegStr HKLM "${UNINSTALL}" DisplayName "$(NAME)"
    WriteRegStr HKLM "${UNINSTALL}" DisplayVersion "${VERSION}"
    WriteRegStr HKLM "${UNINSTALL}" DisplayIcon "$INSTDIR\open-dl120th.exe"
    WriteRegStr HKLM "${UNINSTALL}" InstallLocation "$INSTDIR"
    WriteRegStr HKLM "${UNINSTALL}" UninstallString '"$INSTDIR\uninstall.exe"'
    WriteRegDWORD HKLM "${UNINSTALL}" NoModify 1
    WriteRegDWORD HKLM "${UNINSTALL}" NoRepair 1

    DetailPrint "$(DRIVER)"
    !insertmacro driver ""
    ${If} $0 != 0
        SetDetailsView show
        SetErrorLevel 1
        MessageBox MB_ICONEXCLAMATION "$(NO_DRIVER)" /SD IDOK
    ${EndIf}
SectionEnd

; the measurements in the documents folder stay
Section Uninstall
    !insertmacro closed "$INSTDIR\open-dl120th.exe"
    !insertmacro closed "$INSTDIR\dl120th.exe"
    !insertmacro driver "-Remove"
    ; installed in either language
    Delete "$SMPROGRAMS\Datenlogger.lnk"
    Delete "$SMPROGRAMS\Data Logger.lnk"
    Delete "$INSTDIR\dl120th.inf"
    Delete "$INSTDIR\driver.ps1"
    Delete "$INSTDIR\LICENSE-MIT"
    Delete "$INSTDIR\LICENSE-APACHE"
    Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegKey HKLM "${UNINSTALL}"
SectionEnd
