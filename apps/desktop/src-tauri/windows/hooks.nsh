; What the app itself adds to Windows after it is installed, and the
; uninstaller therefore has to take away: the entry that lets it show
; notifications (src/alert.rs writes it when a scan first ends).
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
  ${EndIf}
!macroend
