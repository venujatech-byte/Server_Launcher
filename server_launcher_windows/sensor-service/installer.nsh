!macro StopServerLauncherSensors
  nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "try { $$s=Get-Service -Name ServerLauncherSensors -ErrorAction SilentlyContinue; if ($$s -and $$s.Status -ne 1) { if ($$s.Status -ne 3) { $$s.Stop() }; $$s.WaitForStatus([ServiceProcess.ServiceControllerStatus]::Stopped,[TimeSpan]::FromSeconds(20)) } } catch { exit 1 }"'
  Pop $0
  Pop $1
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${If} $INSTDIR == "$PROGRAMFILES64\Server Launcher"
    !insertmacro StopServerLauncherSensors
    ${If} $0 != "0"
      Abort "Close or stop the Server Launcher Sensors service before updating."
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Never register a privileged executable from a per-user or custom directory.
  ${If} $INSTDIR == "$PROGRAMFILES64\Server Launcher"
  ${AndIf} ${FileExists} "$INSTDIR\sensor-service\ServerLauncherSensors.exe"
    ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\PawnIO" "ImagePath"
    StrCmp $0 "" 0 sensor_driver_ready
    ExecWait '"$INSTDIR\sensor-service\PawnIO_setup.exe" -install -silent' $0
    ${If} $0 == "3010"
      SetRebootFlag true
    ${ElseIf} $0 != "0"
    ${AndIf} $0 != "183"
      DetailPrint "PawnIO setup returned $0. Advanced hardware readings may be unavailable."
    ${EndIf}
sensor_driver_ready:
    nsExec::ExecToLog '"$SYSDIR\sc.exe" create ServerLauncherSensors binPath= "\"$INSTDIR\sensor-service\ServerLauncherSensors.exe\"" start= auto DisplayName= "Server Launcher Sensors"'
    Pop $0
    ${If} $0 == "1073"
      nsExec::ExecToLog '"$SYSDIR\sc.exe" config ServerLauncherSensors binPath= "\"$INSTDIR\sensor-service\ServerLauncherSensors.exe\"" start= auto'
      Pop $0
    ${EndIf}
    ${If} $0 != "0"
      MessageBox MB_OK|MB_ICONEXCLAMATION "Server Launcher Sensors could not be registered (error $0). Measured CPU and GPU power may be unavailable." /SD IDOK
    ${Else}
      nsExec::ExecToLog '"$SYSDIR\sc.exe" start ServerLauncherSensors'
      Pop $0
      ${If} $0 != "0"
      ${AndIf} $0 != "1056"
        MessageBox MB_OK|MB_ICONEXCLAMATION "Server Launcher Sensors could not start (error $0). Measured CPU and GPU power may be unavailable." /SD IDOK
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $INSTDIR == "$PROGRAMFILES64\Server Launcher"
    !insertmacro StopServerLauncherSensors
    ${If} $0 != "0"
      Abort "Stop the Server Launcher Sensors service before uninstalling."
    ${EndIf}
    nsExec::ExecToLog '"$SYSDIR\sc.exe" delete ServerLauncherSensors'
    Pop $0
  ${EndIf}
!macroend
