; Gives folders back to File Explorer before the program goes, or they would not open any more.
; The same keys as in crates/vynk-core/src/takeover.rs.
!macro VYNK_GIVE_BACK KIND
  ReadRegStr $0 HKCU "Software\Classes\${KIND}\shell" ""
  ${If} $0 == "vynkfiles"
    ReadRegStr $1 HKCU "Software\Classes\${KIND}\shell" "before-vynkfiles"
    ${If} $1 == ""
      DeleteRegValue HKCU "Software\Classes\${KIND}\shell" ""
    ${Else}
      WriteRegStr HKCU "Software\Classes\${KIND}\shell" "" $1
    ${EndIf}
  ${EndIf}
  DeleteRegValue HKCU "Software\Classes\${KIND}\shell" "before-vynkfiles"
  DeleteRegKey HKCU "Software\Classes\${KIND}\shell\vynkfiles"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; an update also uninstalls, but the program stays
  ${If} $UpdateMode <> 1
    !insertmacro VYNK_GIVE_BACK "Directory"
    !insertmacro VYNK_GIVE_BACK "Drive"
    ReadRegStr $0 HKCU "Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" ""
    ${If} $0 == "$\"$INSTDIR\vynk-files.exe$\""
      DeleteRegKey HKCU "Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"
    ${EndIf}
  ${EndIf}
!macroend
