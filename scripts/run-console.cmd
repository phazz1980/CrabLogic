@echo off
rem Starts CrabLogic with a console (extra arguments pass on, e.g. --no-gpu), to see why the window does not open.
rem Put it next to crablogic-tauri.exe (or run it from the repository after a build).
cd /d "%~dp0"
set EXE=crablogic-tauri.exe
if not exist "%EXE%" set EXE=..\target\release\crablogic-tauri.exe
if not exist "%EXE%" set EXE=..\target\debug\crablogic-tauri.exe
if not exist "%EXE%" (
  echo crablogic-tauri.exe not found.
  pause
  exit /b 1
)
echo Starting %EXE% --console %*
"%EXE%" --console %*
echo Exit code: %ERRORLEVEL%
pause
