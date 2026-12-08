!macro NSIS_HOOK_POSTINSTALL
  ; If user already enabled autostart, silently migrate or refresh its path to zero-delay Task Scheduler
  nsExec::Exec '"$INSTDIR\miru.exe" --migrate-autostart'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Stop and remove the optional Miru NTFS index service if installed
  nsExec::Exec 'sc.exe stop MiruIndexSvc'
  Sleep 500
  nsExec::Exec 'sc.exe delete MiruIndexSvc'
  ; Remove scheduled task and legacy Run autostart entries cleanly
  nsExec::Exec '"$INSTDIR\miru.exe" --unregister-autostart'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Miru"
!macroend
