@echo off
chcp 65001 > nul
setlocal EnableExtensions
set "HOLD_ON_EXIT=1"
REM shift moves %0 too, so remember the script directory before parsing options.
set "SCRIPT_DIR=%~dp0"
REM Options (any order): --no-hold, --cpu (dev only: LOTT_DEV_FORCE_CPU=1 treats the GPU as absent)
:parse_args
if "%~1"=="" goto :args_done
if /I "%~1"=="--no-hold" set "HOLD_ON_EXIT=0"
if /I "%~1"=="--cpu" set "LOTT_DEV_FORCE_CPU=1"
shift
goto :parse_args
:args_done
if "%LOTT_DEV_FORCE_CPU%"=="1" echo [DEV] LOTT_DEV_FORCE_CPU=1: running speech engines on CPU only.

REM Development launcher for the Full edition (Vulkan: NVIDIA, AMD, and Intel; CPU without a GPU).
REM Speech engines: python_sidecar\speech-engines.
REM Setup command (npm, speech engines, models, LGPL ffmpeg):
REM   scripts\setup-dev.bat
cd /d "%SCRIPT_DIR%.."
set "FRONTEND_URL=http://127.0.0.1:4200"

if not exist "python_sidecar\speech-engines\whisper\bin\whisper-cli.exe" goto :err_engines
if not exist "python_sidecar\speech-engines\nemo\bin\nemo-speech.exe" goto :err_engines
if not exist "python_sidecar\speech-engines\cohere\bin\lott-cohere.exe" goto :err_engines
if not exist "src-tauri\resources\ffmpeg\ffmpeg.exe" (
  echo [WARN] LGPL ffmpeg was not found in src-tauri\resources\ffmpeg. Audio decoding falls back to ffmpeg on PATH.
  echo        To fetch it: scripts\setup-dev.bat --skip-npm --skip-engines --skip-models
)
if "%LOTT_DEV_WINDOW_FOCUS_DEBOUNCE_MS%"=="" set "LOTT_DEV_WINDOW_FOCUS_DEBOUNCE_MS=1800"

where npm >nul 2>&1
if errorlevel 1 goto :err_npm
where cargo >nul 2>&1
if errorlevel 1 goto :err_cargo
if not exist "node_modules\@tauri-apps\cli" goto :err_node_modules
if not exist "frontend\node_modules" goto :err_node_modules

call :check_frontend
if not errorlevel 1 (
  echo [OK] Angular dev server is already running: %FRONTEND_URL%
  goto :start_tauri
)
echo Starting Angular dev server in background...
start /b cmd /c "npm.cmd --prefix frontend run start"
echo Waiting for frontend startup: %FRONTEND_URL%
for /l %%i in (1,1,90) do (
  call :check_frontend
  if not errorlevel 1 goto :frontend_ready
  timeout /t 1 >nul
)
goto :err_frontend

:frontend_ready
echo [OK] Angular dev server is ready: %FRONTEND_URL%

:start_tauri
echo Starting Tauri dev (Full edition)...
call npm run tauri:dev -- --config tauri.dev.windows.override.json
if errorlevel 1 goto :err_tauri
goto :hold_success

:check_frontend
powershell -NoProfile -ExecutionPolicy Bypass -Command "try { $r = Invoke-WebRequest -UseBasicParsing -Uri '%FRONTEND_URL%' -TimeoutSec 1; if ($r.StatusCode -ge 200 -and $r.StatusCode -lt 500) { exit 0 }; exit 1 } catch { exit 1 }"
exit /b %ERRORLEVEL%

:err_engines
echo [ERROR] ggml speech engines were not found. Run:
echo         scripts\setup-dev.bat
goto :hold_error

:err_npm
echo [ERROR] npm was not found. Install Node.js (LTS), then run: scripts\setup-dev.bat
goto :hold_error

:err_cargo
echo [ERROR] cargo was not found. Install Rustup (winget install Rustlang.Rustup), reopen the terminal, then rerun.
goto :hold_error

:err_node_modules
echo [ERROR] npm packages are not installed. Run:
echo         scripts\setup-dev.bat --skip-engines --skip-models --skip-ffmpeg
goto :hold_error

:err_frontend
echo [ERROR] Angular dev server did not become ready within 90 seconds: %FRONTEND_URL%
goto :hold_error

:err_tauri
echo [ERROR] tauri dev failed.
goto :hold_error

:hold_error
if "%HOLD_ON_EXIT%"=="0" exit /b 1
echo.
echo Type Q and press Enter to close.
goto :hold_loop

:hold_success
if "%HOLD_ON_EXIT%"=="0" exit /b 0
echo.
echo Type Q and press Enter to close.
goto :hold_loop

:hold_loop
set "_HOLD_INPUT="
set /p "_HOLD_INPUT=> "
if /I "%_HOLD_INPUT%"=="Q" exit /b 0
goto :hold_loop
