@echo off
setlocal
cd /d "%~dp0"
title R^&A Velocity Send

:menu
cls
color 0B
echo.
echo   ============================================================
echo                 R ^& A   V E L O C I T Y   S E N D
echo   ============================================================
echo.
echo     [1]  Quick Launch (Dev Mode)
echo     [2]  Full Production Build (App + Uninstaller + Setup)
echo     [3]  Exit
echo.
choice /c 123 /n /m "  Choose 1-3: "
if errorlevel 3 goto :end
if errorlevel 2 goto :build
cargo run --bin ra-velocity-send-portable
if errorlevel 1 goto :failed
goto :menu

:build
cargo build --release --bin ra-velocity-send-portable
if errorlevel 1 goto :failed
cargo build --release --bin ra-velocity-send-uninstall
if errorlevel 1 goto :failed
rem Forget the old Setup, so that it embeds the programs just built.
cargo clean --release -p ra-velocity-installer
if errorlevel 1 goto :failed
cargo build --release --bin ra-velocity-send-setup
if errorlevel 1 goto :failed
set "OUT=%~dp0target\release"
if defined CARGO_TARGET_DIR set "OUT=%CARGO_TARGET_DIR%\release"
echo.
echo   App:         "%OUT%\ra-velocity-send-portable.exe"
echo   Setup:       "%OUT%\ra-velocity-send-setup.exe"
echo   Uninstaller: "%OUT%\ra-velocity-send-uninstall.exe"
echo.
choice /c AIN /n /m "  Launch now? [A]pp, [I]nstaller, [N]o: "
if errorlevel 3 goto :menu
if errorlevel 2 (
    start "" "%OUT%\ra-velocity-send-setup.exe"
    goto :menu
)
start "" "%OUT%\ra-velocity-send-portable.exe"
goto :menu

:failed
echo.
echo   The command failed. See the messages above.
pause
goto :menu

:end
endlocal
color
