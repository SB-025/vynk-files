; The installer: only for this user, so Windows asks for no password. Made by installer/make.mjs, which gives VERSION, EXE, CRT and OUT.
; Folder, names and registry keys are those of the installers before 0.4, so it goes over them.
Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include x64.nsh

!define NAME "VynK Files"
!define PROGRAM "vynk-files.exe"
!define GONE "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "Software\vynk\${NAME}" ""
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "..\app\res\icon.ico"
!define MUI_UNICON "..\app\res\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${PROGRAM}"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!include giveback.nsh

; A program that runs can't be replaced or deleted. A virus scanner may hold it a little longer than it runs, so it gets 8 seconds.
!macro CLOSED
  StrCpy $1 0
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\${PROGRAM}"
      ${Break}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\${PROGRAM}" a
    ${IfNot} ${Errors}
      FileClose $0
      ${Break}
    ${EndIf}
    ${If} $1 < 32
      IntOp $1 $1 + 1
      Sleep 250
      ${Continue}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${NAME} is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY +3
      SetErrorLevel 2
      Abort "${NAME} is open."
  ${Loop}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${NAME} needs a 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section
  !insertmacro CLOSED
  SetOutPath "$INSTDIR"
  File "/oname=${PROGRAM}" "${EXE}"
  ; Microsoft's runtime, which a new PC may not have
  File "${CRT}\msvcp140.dll"
  File "${CRT}\msvcp140_1.dll"
  File "${CRT}\vcruntime140.dll"
  File "${CRT}\vcruntime140_1.dll"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${PROGRAM}"
  ; not again at an update: the user may have removed it
  ReadRegStr $0 HKCU "${GONE}" "DisplayVersion"
  ${If} $0 == ""
    CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${PROGRAM}"
  ${EndIf}
  WriteRegStr HKCU "Software\vynk\${NAME}" "" "$INSTDIR"
  WriteRegStr HKCU "${GONE}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${GONE}" "DisplayIcon" "$\"$INSTDIR\${PROGRAM}$\""
  WriteRegStr HKCU "${GONE}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${GONE}" "Publisher" "vynk"
  WriteRegStr HKCU "${GONE}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr HKCU "${GONE}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${GONE}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${GONE}" "NoModify" 1
  WriteRegDWORD HKCU "${GONE}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${GONE}" "EstimatedSize" "$0"
SectionEnd

Section Uninstall
  !insertmacro CLOSED
  !insertmacro GIVE_BACK
  Delete "$INSTDIR\${PROGRAM}"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\msvcp140_1.dll"
  Delete "$INSTDIR\vcruntime140.dll"
  Delete "$INSTDIR\vcruntime140_1.dll"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR" ; only when nothing else is in it
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegKey HKCU "${GONE}"
  DeleteRegKey HKCU "Software\vynk\${NAME}"
  DeleteRegKey /ifempty HKCU "Software\vynk"
  ; earlier versions of files are in there too, so it stays unless the user says otherwise
  MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONQUESTION "Also delete your ${NAME} settings, tags and the earlier versions of files it kept?$\r$\n$\r$\nYour own files are not touched." /SD IDNO IDNO +3
    RMDir /r "$LOCALAPPDATA\com.vynk.files"
    RMDir /r "$APPDATA\com.vynk.files"
SectionEnd
