; LD FDPI NSIS uninstall hook.
; Restores the user's original proxy (WinINet + WinHTTP) from the crash-safe
; backup and removes the elevated logon task, instead of blindly zeroing
; ProxyEnable / deleting AutoConfigURL.

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "LD FDPI: Uygulama kapatiliyor..."
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM ld-fdpi.exe /T'

  DetailPrint "LD FDPI: Sistem proxy ayarlari yedekten geri yukleniyor..."
  ; --restore-only reads %LOCALAPPDATA%\LD-FDPI\sentinel_proxy_backup.json,
  ; restores ProxyEnable / ProxyServer / ProxyOverride / AutoConfigURL / AutoDetect
  ; (and WinHTTP if it was changed) but only when a dirty session exists.
  nsExec::ExecToLog '"$INSTDIR\ld-fdpi.exe" --restore-only'

  DetailPrint "LD FDPI: Yonetici otomatik baslatma gorevi kaldiriliyor..."
  nsExec::ExecToLog '"$SYSDIR\schtasks.exe" /Delete /TN "LD_FDPI_AutoStart" /F'

  DetailPrint "LD FDPI: SpoofDPI motoru kapatiliyor..."
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM spoofdpi.exe /T'
!macroend
