@echo off
setlocal EnableExtensions DisableDelayedExpansion

rem One-time recording pass for the original launcher. It preserves its normal
rem cache and writes only the pipeline list needed by the warm command.
set "VICTORY_GAME_DIR=%~dp0..\Game"
set "VICTORY_PIPELINE_BOOK=1"
call "%~dp0Play-VIctory.cmd" pareto-residency
exit /b %errorlevel%
