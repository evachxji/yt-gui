@echo off
setlocal
cd /d "%~dp0"

powershell.exe -NoProfile -ExecutionPolicy Bypass -File "package.ps1"
if errorlevel 1 (
    echo.
    echo Package failed.
    pause
    exit /b 1
)

echo.
echo Package completed: dist
pause
