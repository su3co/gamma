; gamma's installer hooks for Windows (bundle > windows > nsis > installerHooks in tauri.conf.json).
;
; The folder of the gamma program goes on the user's PATH, so that `gamma`
; works in a terminal and for agents, as it does on macOS and Linux; the
; uninstaller takes it off again. The folder is handed to PowerShell in an
; environment variable, so no character of it can break the command.

!macro NSIS_HOOK_POSTINSTALL
  System::Call 'Kernel32::SetEnvironmentVariable(t "GAMMA_INSTDIR", t "$INSTDIR")i'
  nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$d = $$env:GAMMA_INSTDIR.TrimEnd('\'); $$p = [Environment]::GetEnvironmentVariable('Path', 'User'); $$parts = @(($$p -split ';') | Where-Object { $$_ -and $$_.TrimEnd('\') -ne $$d }); [Environment]::SetEnvironmentVariable('Path', (($$parts + $$d) -join ';'), 'User')"`
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  System::Call 'Kernel32::SetEnvironmentVariable(t "GAMMA_INSTDIR", t "$INSTDIR")i'
  nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$d = $$env:GAMMA_INSTDIR.TrimEnd('\'); $$p = [Environment]::GetEnvironmentVariable('Path', 'User'); $$parts = @(($$p -split ';') | Where-Object { $$_ -and $$_.TrimEnd('\') -ne $$d }); [Environment]::SetEnvironmentVariable('Path', ($$parts -join ';'), 'User')"`
!macroend
