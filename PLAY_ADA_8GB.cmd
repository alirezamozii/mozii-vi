@echo off
rem One-click start on Darner tuned for 8 GB NVIDIA RTX 40/50 Laptops (Ada/Blackwell). ASCII only.
rem   PLAY_ADA_8GB.cmd          menu
rem   PLAY_ADA_8GB.cmd 1..4     start that mode directly
rem   PLAY_ADA_8GB.cmd check    only show paths and what is ready
setlocal
set "PS1=%~dp0scripts\play-ada-8gb.ps1"
set "PSH=powershell"
where pwsh >nul 2>nul && set "PSH=pwsh"
if not exist "%PS1%" (
  echo Not found: %PS1%
  pause
  exit /b 1
)
if /i not "%~1"=="check" goto :menu
%PSH% -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -Check
set "RC=%errorlevel%"
pause
exit /b %RC%
:menu
set "PICK=%~1"
if not "%PICK%"=="" goto :run

echo ==============================================================
echo   Darner, RTX 40/50 8 GB Laptop Profile (Ada / Blackwell)
echo   (VRAM 6.2 GB cap, Residency Max, GPU Detile, E-Core BG, VRS)
echo ==============================================================
echo   1. 60 FPS Crisp:   Series S + DLSS Quality, Reflex On (recommended)
echo   2. Max Smoothness: Series S + DLSS Balanced, Reflex Boost, 60 FPS
echo   3. Hardware RT:    Series S + DLSS Balanced + DXR 1.1 Compacted BLAS
echo   4. High Refresh:   Series S + DLSS Quality, Reflex On, Uncapped FPS
echo   Q. Quit
echo.
choice /c 1234Q /n /m "Choose 1-4 or Q: "
if errorlevel 5 goto :end
if errorlevel 4 (set "PICK=4") else if errorlevel 3 (set "PICK=3") else if errorlevel 2 (set "PICK=2") else (set "PICK=1")

:run
echo.
%PSH% -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -Mode %PICK%

:end
echo.
pause
