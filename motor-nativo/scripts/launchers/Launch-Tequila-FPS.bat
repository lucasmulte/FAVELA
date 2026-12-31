@echo off
setlocal
cd /d "%~dp0"

tasklist /FI "IMAGENAME eq tequila-launcher.exe" 2>nul | find /I "tequila-launcher.exe" >nul
if not errorlevel 1 (
    echo [WARN] tequila-launcher.exe is already running.
    echo        Close the open Tequila Launcher window first so this launch starts with a clean default environment.
    pause
    exit /b 1
)

set "TEQUILA_FPS_ALL="
set "TEQUILA_FPS_TIER2="
echo Launching Tequila Launcher (Tequila-FPS default: Tier-0 + PGO ON, Tier-2 OFF)...
start "" "%~dp0tequila-launcher.exe"
endlocal
