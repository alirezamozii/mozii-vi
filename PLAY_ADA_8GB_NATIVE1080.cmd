@echo off
rem One-click Native 1080p internal scene launcher for 8 GB NVIDIA RTX 40/50 Laptops. ASCII only.
rem Uses Series X preset with -Res 1080to1440 (1920x1080 scene on 2560x1440 UI stage),
rem compacted DXR 1.1 HWRT, GPU detiling, E-core offloading, VRS mask, IoRing, MMCSS/AVX2 audio,
rem raw mouse, DRS 92-100 pct, NVML HUD, 1-frame latency cap, and Reflex On.
rem   PLAY_ADA_8GB_NATIVE1080.cmd          start mode 5
rem   PLAY_ADA_8GB_NATIVE1080.cmd check    only show paths and what is ready
setlocal
set "PS1=%~dp0scripts\play-ada-8gb.ps1"
set "PSH=powershell"
where pwsh >nul 2>nul && set "PSH=pwsh"
if not exist "%PS1%" (
  echo Not found: %PS1%
  pause
  exit /b 1
)
if /i "%~1"=="check" (
  %PSH% -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -Mode 5 -Check
  set "RC=%errorlevel%"
  pause
  exit /b %RC%
)
%PSH% -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -Mode 5
echo.
pause
