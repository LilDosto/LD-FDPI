; LD FDPI NSIS installer & uninstaller hooks.
; Restores the user's original proxy (WinINet + WinHTTP) from the crash-safe
; backup, logs a non-blocking notice when installing outside Program Files,
; removes RunOnce self-healing, cleans legacy files, and deletes the elevated
; logon task. Never blocks passive (/P) or silent (/S) auto-updates.

!macro NSIS_HOOK_PREINSTALL
  DetailPrint "LD FDPI: Kurulum dizini ve mevcut surecler kontrol ediliyor..."
  StrLen $0 "$PROGRAMFILES64\"
  StrCpy $1 "$INSTDIR" $0
  StrCmp $1 "$PROGRAMFILES64\" _ld_pre_dir_ok
    StrLen $0 "$PROGRAMFILES\"
    StrCpy $1 "$INSTDIR" $0
    StrCmp $1 "$PROGRAMFILES\" _ld_pre_dir_ok
      DetailPrint "LD FDPI uyari: Program Files disindaki kurulumlarda yonetici otomatik baslatma kisitlanir ($INSTDIR)."
  _ld_pre_dir_ok:

  DetailPrint "LD FDPI: Yukseltme oncesi ag ve surecler guvenle hazirlaniyor..."
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM ld-fdpi.exe /T'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM spoofdpi.exe /T'
  Pop $0
  Sleep 500

  IfFileExists "$INSTDIR\ld-fdpi.exe" 0 _ld_pre_after_restore
    nsExec::ExecToLog '"$INSTDIR\ld-fdpi.exe" --restore-only'
    Pop $0
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\RunOnce" "LD_FDPI_StaleCleanup"
  _ld_pre_after_restore:

  nsExec::ExecToLog '"$SYSDIR\schtasks.exe" /Delete /TN "LD_FDPI_AutoStart" /F'
  Pop $0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "LD FDPI: Uygulama kapatiliyor..."
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM ld-fdpi.exe /T'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /IM spoofdpi.exe /T'
  Pop $0

  DetailPrint "LD FDPI: Sistem proxy ayarlari yedekten geri yukleniyor..."
  ; --restore-only reads %LOCALAPPDATA%\LD-FDPI\sentinel_proxy_backup.json,
  ; restores ProxyEnable / ProxyServer / ProxyOverride / AutoConfigURL / AutoDetect
  ; (and WinHTTP if it was changed) but only when a dirty session exists.
  IfFileExists "$INSTDIR\ld-fdpi.exe" 0 _ld_fallback_proxy
    nsExec::ExecToLog '"$INSTDIR\ld-fdpi.exe" --restore-only'
    Pop $0
    Goto _ld_after_restore
  _ld_fallback_proxy:
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyServer"
    StrCpy $1 $0 10
    StrCmp $1 "127.0.0.1:" 0 _ld_after_restore
      WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyEnable" 0
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyServer"
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "AutoConfigURL"
  _ld_after_restore:
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\RunOnce" "LD_FDPI_StaleCleanup"

  DetailPrint "LD FDPI: Yonetici otomatik baslatma gorevi kaldiriliyor..."
  nsExec::ExecToLog '"$SYSDIR\schtasks.exe" /Delete /TN "LD_FDPI_AutoStart" /F'
  Pop $0

  DetailPrint "LD FDPI: Eski surum kalintilari temizleniyor..."
  nsExec::ExecToLog '"$SYSDIR\sc.exe" stop "AmneziaWGTunnel$$ld-fdpi"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\sc.exe" delete "AmneziaWGTunnel$$ld-fdpi"'
  Pop $0
  Delete "$LOCALAPPDATA\LD-FDPI\ld-fdpi.conf"

  DetailPrint "LD FDPI: LAN firewall kurali ve DNS onbellegi temizleniyor..."
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="LD_FDPI_LAN_Share"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="LD_FDPI_LAN_Proxy"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="LD_FDPI_LAN_PAC"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\ipconfig.exe" /flushdns'
  Pop $0
!macroend
