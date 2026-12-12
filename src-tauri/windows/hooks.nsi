!macro NSIS_HOOK_PREUNINSTALL
  ; Always stop the optional Miru NTFS index service so miru.exe is not file-locked
  nsExec::Exec 'sc.exe stop MiruIndexSvc'
  Sleep 500
  ${If} $UpdateMode <> 1
    nsExec::Exec 'sc.exe delete MiruIndexSvc'
    ; Remove scheduled task and legacy Run autostart entries cleanly
    nsExec::Exec '"$INSTDIR\miru.exe" --unregister-autostart'
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Miru"
  ${EndIf}
!macroend
