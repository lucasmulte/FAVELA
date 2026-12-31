@echo off
setlocal
cd /d "%~dp0"

tasklist /FI "IMAGENAME eq tequila-launcher.exe" 2>nul | find /I "tequila-launcher.exe" >nul
if not errorlevel 1 (
    echo [WARN] tequila-launcher.exe is already running.
    echo        Close the open Tequila Launcher window first so the new process inherits TEQUILA_FPS_ALL=0.
    echo        (Or paste TEQUILA_FPS_ALL=0 into Launcher ^> Debug ^> Environment Variables.)
    pause
    exit /b 1
)

set "TEQUILA_FPS_ALL=0"
set "TEQUILA_FPS_TIER2="
echo Launching Tequila Launcher with TEQUILA_FPS_ALL=0 (all gated Tequila-FPS optimizations OFF, same binary)...
start "" "%~dp0tequila-launcher.exe"
endlocal
