@echo off
setlocal EnableExtensions DisableDelayedExpansion

rem Keep all rendering and the title's working set on the RTX 5060.
rem The RTX 3050 remains available to Windows for displays and background apps.
set "VICTORY_GAME_DIR=%~dp0..\Game"
set "VICTORY_D3D12_ADAPTER=NVIDIA GeForce RTX 5060"

call "%~dp0Play-VIctory.cmd" pareto-residency
exit /b %errorlevel%
