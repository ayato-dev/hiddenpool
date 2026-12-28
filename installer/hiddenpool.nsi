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
; A file that cannot be written ends the installation. In silence it would be left out without a word.
AllowSkipFiles off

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
!define AUTOSTART "Software\Microsoft\Windows\CurrentVersion\Run"
; What the program answers when it runs, see crates/hp-app/src/uninstall.rs.
!define RUNS 3
; Beside the program: the folders with data it could not delete, see the same file.
!define LEFT "left.txt"
; Beside the program too: the new files until all of them are there, and then those of the version
; before. The next start of the program deletes what is still there, see crates/hp-app/src/after.
!define NEW "hiddenpool.new"
!define OLD "hiddenpool.old"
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
LangString StillRuns ${LANG_ENGLISH} "HiddenPool is still in use. Close it, the browsers opened from it and the programs whose AI agents work with it, then click Retry."
LangString StillRuns ${LANG_RUSSIAN} "HiddenPool ещё используется. Закройте его, открытые из него браузеры и программы, чьи ИИ-агенты с ним работают, затем нажмите «Повтор»."
LangString RemoveTitle ${LANG_ENGLISH} "Uninstall HiddenPool"
LangString RemoveTitle ${LANG_RUSSIAN} "Удаление HiddenPool"
LangString RemoveText ${LANG_ENGLISH} "You can keep your data or delete it together with the program."
LangString RemoveText ${LANG_RUSSIAN} "Данные можно оставить или удалить вместе с программой."
LangString RemoveData ${LANG_ENGLISH} "Also delete profiles, proxies, settings and browsers"
LangString RemoveData ${LANG_RUSSIAN} "Удалить также профили, прокси, настройки и браузеры"
LangString ForGood ${LANG_ENGLISH} "They cannot be recovered."
LangString ForGood ${LANG_RUSSIAN} "Восстановить их будет невозможно."
LangString SomeStay ${LANG_ENGLISH} "Some data could not be deleted. A browser may still be open. Close it and delete manually:$\n$Left"
LangString SomeStay ${LANG_RUSSIAN} "Не удалось удалить часть данных. Возможно, ещё открыт браузер. Закройте его и удалите вручную:$\n$Left"

; The folder of the copy that is here already.
Var Present
; What it is asked before anything is done to it.
Var Question
; Where its files wait until all the new ones are in place. Empty: nothing has changed yet.
Var Aside
; How many of the new files are in place.
Var Changed
Var RemovesData
Var DataBox
; The folders with data that could not be deleted.
Var Left

!macro WaitUntilFree un message
; Asks the program the `$Question` until nobody uses it, and leaves its answer in $0. It knows
; better than a list of processes: the network of an open browser is a process with the same name.
Function ${un}WaitUntilFree
  ; Without the program nobody answers, and nothing of what was asked is done.
  StrCpy $0 1
  StrCpy $1 0
  ${Do}
    ${IfNot} ${FileExists} "$Present\${EXE}"
      ${ExitDo}
    ${EndIf}
    ExecWait '"$Present\${EXE}" $Question' $0
    ${If} $0 <> ${RUNS}
      ${ExitDo}
    ${EndIf}
    ${If} ${Silent}
      ; The program that is being replaced has just been asked to end.
      IntOp $1 $1 + 1
      ${If} $1 > 60
        Abort
      ${EndIf}
      Sleep 1000
    ${Else}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(${message})" IDRETRY +2
      Quit
    ${EndIf}
  ${Loop}
FunctionEnd
!macroend
!insertmacro WaitUntilFree "" IsRunning
!insertmacro WaitUntilFree "un." StillRuns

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

; Everything an installation consists of. The program itself is the last: until it changes, it is
; the one before.
!macro ForEachFile act
  !insertmacro ${act} "${CONSOLE}"
  !insertmacro ${act} "LICENSE-MIT"
  !insertmacro ${act} "LICENSE-APACHE"
  !insertmacro ${act} "NOTICE"
  !insertmacro ${act} "THIRD_PARTY_LICENSES.txt"
  !insertmacro ${act} "uninstall.exe"
  !insertmacro ${act} "${EXE}"
!macroend

; Waits until the new file is on the disk: what Windows has only in its memory goes with the power.
!macro Flush name
  ; GENERIC_WRITE, FILE_SHARE_READ and OPEN_EXISTING.
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\${NEW}\${name}", i 0x40000000, i 1, p 0, i 3, i 0, p 0) p .r1'
  System::Call 'kernel32::FlushFileBuffers(p r1)'
  System::Call 'kernel32::CloseHandle(p r1)'
!macroend

; Windows does not let anybody write over a program that runs, and a helper of an agent may
; still do. But it can be moved.
!macro Change name
  ${If} ${FileExists} "$Present\${name}"
    ClearErrors
    Rename "$Present\${name}" "$Aside\${name}"
    ${If} ${Errors}
      Abort
    ${EndIf}
  ${EndIf}
  ; In a folder the person has chosen there may be something of the same name.
  Delete "$INSTDIR\${name}"
  StrCpy $1 0
  ${Do}
    ClearErrors
    Rename "$INSTDIR\${NEW}\${name}" "$INSTDIR\${name}"
    ${IfNot} ${Errors}
      ${ExitDo}
    ${EndIf}
    ; An antivirus may be looking at a file that has just come.
    IntOp $1 $1 + 1
    ${If} $1 > 20
      Abort
    ${EndIf}
    Sleep 250
  ${Loop}
  IntOp $Changed $Changed + 1
!macroend

; The first of them have changed. The next one is where it was or aside.
!macro PutBack name
  ${If} $Changed > 0
    Delete "$INSTDIR\${name}"
    IntOp $Changed $Changed - 1
  ${EndIf}
  Rename "$Aside\${name}" "$Present\${name}"
!macroend

; The program puts this entry there itself, see crates/hp-core/src/app_env.rs. In another folder
; Windows has to find it as well.
Function KeepAutostart
  ReadRegStr $0 HKCU "${AUTOSTART}" "HiddenPool"
  StrCpy $1 '"$Present\${EXE}"'
  StrLen $2 $1
  StrCpy $3 $0 $2
  ${If} $3 == $1
    StrCpy $0 $0 "" $2
    WriteRegStr HKCU "${AUTOSTART}" "HiddenPool" '"$INSTDIR\${EXE}"$0'
  ${EndIf}
FunctionEnd

Section
  ; A copy in another folder gives way as well: its uninstaller would take away the entries of this
  ; one.
  ReadRegStr $Present HKCU "${KEY}" "InstallLocation"
  ${IfNot} ${FileExists} "$Present\${EXE}"
    StrCpy $Present $INSTDIR
  ${EndIf}

  ; This takes seconds, and the installation may be cut off meanwhile. So nothing changes until all of
  ; it is there, and then only names do.
  RMDir /r "$INSTDIR\${NEW}"
  SetOutPath "$INSTDIR\${NEW}"
  File "${SOURCE}\${EXE}"
  File "${SOURCE}\${CONSOLE}"
  File "${SOURCE}\LICENSE-MIT"
  File "${SOURCE}\LICENSE-APACHE"
  File "${SOURCE}\NOTICE"
  File "${SOURCE}\THIRD_PARTY_LICENSES.txt"
  ClearErrors
  WriteUninstaller "$INSTDIR\${NEW}\uninstall.exe"
  ${If} ${Errors}
    Abort
  ${EndIf}
  !insertmacro ForEachFile Flush

  ; As late as this: until now anybody could open the program, and it needs the files it has begun with.
  StrCpy $Question "instance-status"
  Call WaitUntilFree

  ; A new folder each time: a helper may still run from the last one.
  ClearErrors
  CreateDirectory "$Present\${OLD}"
  GetTempFileName $Aside "$Present\${OLD}"
  Delete $Aside
  CreateDirectory $Aside
  ${If} ${Errors}
    Abort
  ${EndIf}
  !insertmacro ForEachFile Change
  SetOutPath "$INSTDIR"
  RMDir "$INSTDIR\${NEW}"
  RMDir /r "$Present\${OLD}"
  RMDir "$Present"
  Call KeepAutostart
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

; An update asks for it with /R.
Function StartAgain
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
        ; The same folder: a backslash before the quote would belong to the name.
        Exec '"$INSTDIR\${EXE}" --data-dir "$2\."'
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  Call StartAgain
FunctionEnd

; Everything is as it was before, and the person gets the program back.
Function .onInstFailed
  ${If} $Aside != ""
    !insertmacro ForEachFile PutBack
    ; Only empty folders go.
    RMDir "$Aside"
    RMDir "$Present\${OLD}"
  ${EndIf}
  SetOutPath "$TEMP"
  RMDir /r "$INSTDIR\${NEW}"
  RMDir "$INSTDIR"
  StrCpy $INSTDIR $Present
  Call StartAgain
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

; Reads the folders the program has written down.
Function un.HearWhatIsLeft
  StrCpy $Left ""
  ClearErrors
  FileOpen $1 "$INSTDIR\${LEFT}" r
  ${DoUntil} ${Errors}
    FileReadUTF16LE $1 $2
    StrCpy $Left "$Left$2"
  ${Loop}
  FileClose $1
  Delete "$INSTDIR\${LEFT}"
  ${If} $Left == ""
    ; It could not even look for them.
    StrCpy $Left "$LOCALAPPDATA\HiddenPool"
  ${EndIf}
FunctionEnd

!macro Remove name
  Delete "$INSTDIR\${name}"
!macroend

Section "Uninstall"
  StrCpy $Present $INSTDIR
  StrCpy $Question "uninstall-cleanup"
  ; The program knows where its data are, even when the person has moved them: it has written that
  ; down in the key below.
  ${If} $RemovesData = 1
    StrCpy $Question "uninstall-cleanup --remove-data"
  ${EndIf}
  Call un.WaitUntilFree
  ${If} $RemovesData = 1
  ${AndIf} $0 <> 0
    Call un.HearWhatIsLeft
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(SomeStay)" /SD IDOK
  ${EndIf}
  ; Only what has been installed: the person may have put something else here.
  Delete "$INSTDIR\${EXE}"
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    ; Somebody holds it. The uninstaller stays for another try.
    Abort
  ${EndIf}
  !insertmacro ForEachFile Remove
  Delete "$INSTDIR\hiddenpool*.old"
  RMDir /r "$INSTDIR\${OLD}"
  RMDir /r "$INSTDIR\${NEW}"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  DeleteRegKey HKCU "${KEY}"
  ; The program does it itself, if it is still there.
  DeleteRegValue HKCU "${AUTOSTART}" "HiddenPool"
  ; The name under which Windows shows our notifications.
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\HiddenPool"
SectionEnd
