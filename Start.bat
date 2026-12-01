@echo off
chcp 65001 >nul

:: Переходим в папку, где лежит сам этот батник (и Play-VIctory.cmd)
cd /d "%~dp0"

:: Проверяем, на месте ли Play-VIctory.cmd
if not exist "Play-VIctory.cmd" (
    echo ОШИБКА: Файл Play-VIctory.cmd не найден!
    echo Положите этот батник в ту же папку, где лежит Play-VIctory.cmd.
    pause
    exit /b
)

echo Выберите папку с игрой...

:: Запуск диалогового окна выбора папки
for /f "delims=" %%i in ('powershell -NoProfile -Command "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; $f.Description = 'Выберите папку с игрой'; if ($f.ShowDialog() -eq 'OK') { $f.SelectedPath }"') do set "VICTORY_GAME_DIR=%%i"

if "%VICTORY_GAME_DIR%"=="" (
    echo Папка не выбрана. Выход.
    pause
    exit /b
)

echo.
echo Папка с игрой: %VICTORY_GAME_DIR%
echo Запуск Play-VIctory.cmd...
echo.

:: Запускаем скрипт из текущей папки, но переменная VICTORY_GAME_DIR уже хранит путь к игре
call Play-VIctory.cmd pareto-residency

pause