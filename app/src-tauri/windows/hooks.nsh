; gamma's installer hooks for Windows (bundle > windows > nsis > installerHooks in tauri.conf.json).
;
; The folder of the gamma program goes on the user's PATH, so that `gamma`
; works in a terminal and for agents, as it does on macOS and Linux; the
; uninstaller takes it off again.
;
; The gamma program (the hub, the MCP servers agents start, commands in
; terminals) runs from the same folder, and Windows lets no running program's
; file be replaced or deleted: the installer, which closes the desktop app
; itself, and the uninstaller first stop the gamma programs started from this
; folder. The hub keeps its address file, hub.json, in this folder
; (%LOCALAPPDATA%\gamma); one left by a stopped hub is removed.
;
; The folder is handed to PowerShell in an environment variable, so no
; character of it can break the commands.

!macro GAMMA_SET_INSTDIR
  System::Call 'Kernel32::SetEnvironmentVariable(t "GAMMA_INSTDIR", t "$INSTDIR")i'
!macroend

!macro GAMMA_STOP_PROGRAMS
  !insertmacro GAMMA_SET_INSTDIR
  nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$exe = Join-Path $$env:GAMMA_INSTDIR 'gamma.exe'; Get-Process gamma -ErrorAction SilentlyContinue | Where-Object { $$_.Path -eq $$exe } | ForEach-Object { $$_.Kill(); [void]$$_.WaitForExit(10000) }; $$f = Join-Path $$env:GAMMA_INSTDIR 'hub.json'; if (Test-Path $$f) { $$h = Get-Content $$f -Raw | ConvertFrom-Json; if (-not (Get-Process -Id $$h.pid -ErrorAction SilentlyContinue)) { Remove-Item $$f } }"`
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro GAMMA_STOP_PROGRAMS
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro GAMMA_SET_INSTDIR
  nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$d = $$env:GAMMA_INSTDIR.TrimEnd('\'); $$p = [Environment]::GetEnvironmentVariable('Path', 'User'); $$parts = @(($$p -split ';') | Where-Object { $$_ -and $$_.TrimEnd('\') -ne $$d }); [Environment]::SetEnvironmentVariable('Path', (($$parts + $$d) -join ';'), 'User')"`
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro GAMMA_STOP_PROGRAMS
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro GAMMA_SET_INSTDIR
  nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$d = $$env:GAMMA_INSTDIR.TrimEnd('\'); $$p = [Environment]::GetEnvironmentVariable('Path', 'User'); $$parts = @(($$p -split ';') | Where-Object { $$_ -and $$_.TrimEnd('\') -ne $$d }); [Environment]::SetEnvironmentVariable('Path', ($$parts -join ';'), 'User')"`
!macroend
