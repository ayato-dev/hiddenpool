; Installs HiddenPool for the person who runs it, without administrator rights (08 §6).
;
;   makensis -DVERSION=0.1.0 -DSOURCE=<folder with the program> -DOUTPUT=<file> hiddenpool.nsi
;
; A person sees the window of the program itself (crates/hp-app/src/ui/setup), which starts
; this file once more to do the work in silence. The pages below are for a computer on which that
; window does not open.
;
; Silently: /S, with /FOLDER <folder> for the program, with /R to start it afterwards, and with
; /DATA <folder> if its data lie somewhere else. The uninstaller takes /S as well; the data of the
; person stay unless /REMOVEDATA is there.

Unicode true
; Not /SOLID: that is unpacked under a grey window of NSIS before anything of ours can run.
SetCompressor lzma
RequestExecutionLevel user
ManifestDPIAware true

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!ifndef PRODUCT
  !define PRODUCT "HiddenPool"
!endif
!define EXE "hiddenpool.exe"
!define CONSOLE "hiddenpool-console.exe"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT}"
; What the program answers when it runs, see crates/hp-app/src/uninstall.rs.
!define RUNS 3
; What it answers when it could not open its window, see crates/hp-app/src/ui/setup/mod.rs.
!define NO_WINDOW 70
; Windows 10 22H2.
!define OLDEST_WINDOWS 19045

Name "${PRODUCT}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT}"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
BrandingText " "

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "FileDescription" "${PRODUCT} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "HiddenPool contributors"
VIAddVersionKey "LegalCopyright" "HiddenPool contributors"

!define MUI_ICON "..\crates\hp-app\resources\hiddenpool.ico"
!define MUI_UNICON "..\crates\hp-app\resources\hiddenpool.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckFolder

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

UninstPage custom un.AskAboutData un.HearAboutData
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

LangString OldWindows ${LANG_ENGLISH} "HiddenPool requires 64-bit Windows 10 22H2 or later."
LangString OldWindows ${LANG_RUSSIAN} "Для HiddenPool нужна 64-разрядная Windows 10 22H2 или новее."
LangString DataFolder ${LANG_ENGLISH} "This folder contains HiddenPool data. Choose another folder."
LangString DataFolder ${LANG_RUSSIAN} "В этой папке хранятся данные HiddenPool. Выберите другую папку."
LangString IsRunning ${LANG_ENGLISH} "HiddenPool is running. Close it and click Retry."
LangString IsRunning ${LANG_RUSSIAN} "HiddenPool запущен. Закройте его и нажмите «Повтор»."
LangString RemoveTitle ${LANG_ENGLISH} "Uninstall HiddenPool"
LangString RemoveTitle ${LANG_RUSSIAN} "Удаление HiddenPool"
LangString RemoveText ${LANG_ENGLISH} "You can keep your data or delete it together with the program."
LangString RemoveText ${LANG_RUSSIAN} "Данные можно оставить или удалить вместе с программой."
LangString RemoveData ${LANG_ENGLISH} "Also delete profiles, proxies, settings and browsers"
LangString RemoveData ${LANG_RUSSIAN} "Удалить также профили, прокси, настройки и браузеры"
LangString ForGood ${LANG_ENGLISH} "They cannot be recovered."
LangString ForGood ${LANG_RUSSIAN} "Восстановить их будет невозможно."
LangString SomeStay ${LANG_ENGLISH} "Some data could not be deleted. A browser may still be open. Close it and delete this folder manually:$\n$LOCALAPPDATA\HiddenPool"
LangString SomeStay ${LANG_RUSSIAN} "Не удалось удалить часть данных. Возможно, ещё открыт браузер. Закройте его и удалите папку вручную:$\n$LOCALAPPDATA\HiddenPool"

Var RemovesData
Var DataBox

!macro WaitUntilFree un
; Leaves when nobody uses the program. The program itself knows that better than a list of
; processes: the network of an open browser is a process with the same name.
Function ${un}WaitUntilFree
  StrCpy $1 0
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
      ${ExitDo}
    ${EndIf}
    ExecWait '"$INSTDIR\${EXE}" instance-status' $0
    ${If} $0 <> ${RUNS}
      ${ExitDo}
    ${EndIf}
    ${If} ${Silent}
      ; The program that is being replaced has just been asked to end.
      IntOp $1 $1 + 1
      ${If} $1 > 60
        SetErrorLevel 2
        Quit
      ${EndIf}
      Sleep 1000
    ${Else}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(IsRunning)" IDRETRY +2
      Quit
    ${EndIf}
  ${Loop}
FunctionEnd
!macroend
!insertmacro WaitUntilFree ""
!insertmacro WaitUntilFree "un."

Function .onInit
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
  ${If} $0 < ${OLDEST_WINDOWS}
  ${OrIfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "$(OldWindows)" /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  ${If} ${Silent}
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/FOLDER" $1
    ${IfNot} ${Errors}
      StrCpy $INSTDIR $1
    ${EndIf}
  ${Else}
    InitPluginsDir
    File "/oname=$PLUGINSDIR\${EXE}" "${SOURCE}\${EXE}"
    ; What the files of the only section take, in KB: the window shows how much is there already.
    SectionGetSize 0 $1
    ClearErrors
    ExecWait '"$PLUGINSDIR\${EXE}" setup-window --installer "$EXEPATH" --folder "$INSTDIR" --size $1' $0
    ${IfNot} ${Errors}
    ${AndIf} $0 <> ${NO_WINDOW}
      SetErrorLevel $0
      Quit
    ${EndIf}
  ${EndIf}
FunctionEnd

; The uninstaller deletes the folder of the program, so nothing else may lie there.
Function CheckFolder
  StrCpy $0 "$LOCALAPPDATA\HiddenPool"
  StrLen $1 $0
  StrCpy $2 $INSTDIR $1
  ${If} $2 == $0
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(DataFolder)"
    Abort
  ${EndIf}
FunctionEnd

; Windows does not let anybody write over a program that runs, and a helper of an agent may
; still do. It can get another name, and the next start of the program deletes it.
!macro PutAside name
  ${If} ${FileExists} "$INSTDIR\${name}"
    Delete "$INSTDIR\${name}.old"
    Rename "$INSTDIR\${name}" "$INSTDIR\${name}.old"
  ${EndIf}
!macroend

Section
  Call WaitUntilFree
  SetOutPath "$INSTDIR"
  !insertmacro PutAside "${EXE}"
  !insertmacro PutAside "${CONSOLE}"
  File "${SOURCE}\${EXE}"
  File "${SOURCE}\${CONSOLE}"
  File "${SOURCE}\LICENSE-MIT"
  File "${SOURCE}\LICENSE-APACHE"
  File "${SOURCE}\NOTICE"
  File "${SOURCE}\THIRD_PARTY_LICENSES.txt"
  Delete "$INSTDIR\${EXE}.old"
  Delete "$INSTDIR\${CONSOLE}.old"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "${KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${KEY}" "Publisher" "HiddenPool contributors"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" "$0"
SectionEnd

Function .onInstSuccess
  ${If} ${Silent}
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/R" $1
    ${IfNot} ${Errors}
      ; Its data may lie in another place than usual.
      ${GetOptions} $0 "/DATA" $2
      ${If} ${Errors}
        Exec '"$INSTDIR\${EXE}"'
      ${Else}
        Exec '"$INSTDIR\${EXE}" --data-dir "$2"'
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  StrCpy $RemovesData 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/REMOVEDATA" $1
  ${IfNot} ${Errors}
    StrCpy $RemovesData 1
  ${EndIf}
  ${IfNot} ${Silent}
    ; From a copy: its own file is what has to go.
    InitPluginsDir
    CopyFiles /SILENT "$INSTDIR\${EXE}" "$PLUGINSDIR\${EXE}"
    ClearErrors
    ExecWait '"$PLUGINSDIR\${EXE}" removal-window --folder "$INSTDIR"' $0
    ${IfNot} ${Errors}
    ${AndIf} $0 <> ${NO_WINDOW}
      SetErrorLevel $0
      Quit
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.AskAboutData
  !insertmacro MUI_HEADER_TEXT "$(RemoveTitle)" "$(RemoveText)"
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateCheckbox} 0 8u 100% 14u "$(RemoveData)"
  Pop $DataBox
  ${NSD_CreateLabel} 12u 24u 100% 12u "$(ForGood)"
  Pop $0
  nsDialogs::Show
FunctionEnd

Function un.HearAboutData
  ${NSD_GetState} $DataBox $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $RemovesData 1
  ${EndIf}
FunctionEnd

Section "Uninstall"
  Call un.WaitUntilFree
  ; The program knows where its data are, even when the person has moved them.
  ${If} $RemovesData = 1
    ExecWait '"$INSTDIR\${EXE}" uninstall-cleanup --remove-data' $0
    ${If} $0 <> 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(SomeStay)" /SD IDOK
    ${EndIf}
  ${Else}
    ExecWait '"$INSTDIR\${EXE}" uninstall-cleanup'
  ${EndIf}
  ; Only what has been installed: the person may have put something else here.
  Delete /REBOOTOK "$INSTDIR\${EXE}"
  Delete /REBOOTOK "$INSTDIR\${CONSOLE}"
  Delete /REBOOTOK "$INSTDIR\${EXE}.old"
  Delete /REBOOTOK "$INSTDIR\${CONSOLE}.old"
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\LICENSE-APACHE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\THIRD_PARTY_LICENSES.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  DeleteRegKey HKCU "${KEY}"
  ; The name under which Windows shows our notifications.
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\HiddenPool"
SectionEnd
