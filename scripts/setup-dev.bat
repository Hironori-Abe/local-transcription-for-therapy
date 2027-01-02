@echo off
chcp 65001 > nul
setlocal EnableExtensions

REM Windows development setup (counterpart of scripts/setup-dev.sh).
REM   1. Check prerequisites (Node.js / npm, Rust / cargo, Git, VS 2022 Build Tools)
REM   2. npm install (root and frontend)
REM   3. Build transcribe.cpp / NeMo-Speech.cpp (Vulkan) from pinned commits and fetch models
REM      -> scripts\setup-ggml-speech-windows.ps1 (python_sidecar\speech-engines, python_sidecar\models)
REM   4. Fetch the pinned LGPL ffmpeg CLI (Full only; src-tauri\resources\ffmpeg)
REM      using the build-only embeddable Python (SHA-256 verified; never bundled with the app)
REM Network access is used only by this setup. The app itself does not need it.

REM Resolve the project root before SHIFT changes %0.
for %%I in ("%~dp0..") do set "PROJECT_ROOT=%%~fI"

set "HOLD_ON_EXIT=1"
set "EDITOR=0"
set "SKIP_NPM=0"
set "SKIP_ENGINES=0"
set "SKIP_MODELS=0"
set "SKIP_FFMPEG=0"

:parse_args
if "%~1"=="" goto :args_done
if /I "%~1"=="--editor" set "EDITOR=1" & shift & goto :parse_args
if /I "%~1"=="--skip-npm" set "SKIP_NPM=1" & shift & goto :parse_args
if /I "%~1"=="--skip-engines" set "SKIP_ENGINES=1" & shift & goto :parse_args
if /I "%~1"=="--skip-models" set "SKIP_MODELS=1" & shift & goto :parse_args
if /I "%~1"=="--skip-ffmpeg" set "SKIP_FFMPEG=1" & shift & goto :parse_args
if /I "%~1"=="--no-hold" set "HOLD_ON_EXIT=0" & shift & goto :parse_args
if /I "%~1"=="-h" goto :show_help
if /I "%~1"=="--help" goto :show_help
echo [ERROR] Unknown option: %~1
goto :show_help_error

:args_done
cd /d "%PROJECT_ROOT%"
if "%EDITOR%"=="1" set "SKIP_FFMPEG=1"

if "%EDITOR%"=="1" (
  echo === LoTT development setup: Editor ===
) else (
  echo === LoTT development setup: Full ===
)
echo.

REM ---- 1. Prerequisites -----------------------------------------------------
echo [1/4] Checking prerequisites...
where npm >nul 2>&1
if errorlevel 1 goto :err_npm
for /f "delims=" %%i in ('node --version') do echo [OK] Node.js %%i

where cargo >nul 2>&1
if errorlevel 1 goto :err_cargo
for /f "delims=" %%i in ('cargo --version') do echo [OK] %%i

if "%SKIP_ENGINES%"=="1" goto :prereq_done
where git >nul 2>&1
if errorlevel 1 goto :err_git
for /f "delims=" %%i in ('git --version') do echo [OK] %%i
if not exist "%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" goto :err_vs
echo [OK] Visual Studio Installer found (C++ tools and the Vulkan SDK are checked in step 3)
:prereq_done
echo.

REM ---- 2. npm dependencies --------------------------------------------------
if "%SKIP_NPM%"=="1" (
  echo [2/4] Skipped npm install.
  goto :npm_done
)
echo [2/4] npm install (root)...
call npm install
if errorlevel 1 goto :err_npm_install
echo [2/4] npm install (frontend)...
call npm --prefix frontend install
if errorlevel 1 goto :err_npm_install
:npm_done
echo.

REM ---- 3. Speech engines and models ------------------------------------------
set "ENGINE_ARGS="
if "%EDITOR%"=="1" set "ENGINE_ARGS=%ENGINE_ARGS% -SkipNemo"
if "%SKIP_ENGINES%"=="1" set "ENGINE_ARGS=%ENGINE_ARGS% -SkipBuild"
if "%SKIP_MODELS%"=="1" set "ENGINE_ARGS=%ENGINE_ARGS% -SkipModels"
if "%SKIP_ENGINES%%SKIP_MODELS%"=="11" (
  echo [3/4] Skipped speech engines and models.
  goto :engines_done
)
echo [3/4] Speech engines (transcribe.cpp / NeMo-Speech.cpp, Vulkan) and models...
echo       The first build takes a while. The log folder is shown in the messages.
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-ggml-speech-windows.ps1%ENGINE_ARGS%
if errorlevel 1 goto :err_engines
:engines_done
echo.

REM ---- 4. LGPL ffmpeg (Full only) -------------------------------------------
if "%SKIP_FFMPEG%"=="1" (
  echo [4/4] Skipped LGPL ffmpeg.
  goto :ffmpeg_done
)
echo [4/4] LGPL ffmpeg CLI...
REM Same path as $BuildPythonDir in prepare-vulkan-bundle-windows.ps1 and setup-build-tools.bat.
REM A python.exe on PATH may be the Microsoft Store stub, so it is not used.
set "BUILD_PYTHON=%LOCALAPPDATA%\lott-ggml-speech-build\python-3.12.10-build\python.exe"
if not exist "%BUILD_PYTHON%" (
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\prepare-vulkan-bundle-windows.ps1 -PythonOnly
  if errorlevel 1 goto :err_python
)
if not exist "%BUILD_PYTHON%" goto :err_python
"%BUILD_PYTHON%" scripts\setup_ffmpeg_lgpl.py --platform windows --variant lgpl
if errorlevel 1 goto :err_ffmpeg
:ffmpeg_done
echo.

echo [OK] Setup completed.
if "%EDITOR%"=="1" (
  echo      Start the Editor edition: scripts\run-dev-editor.bat
) else (
  echo      Start the Full edition:   scripts\run-dev.bat
  echo      Start the Editor edition: scripts\run-dev-editor.bat  ^(needs only transcribe.cpp^)
)
goto :hold_success

:err_npm
echo [ERROR] npm was not found. Install Node.js LTS, reopen the terminal, then rerun:
echo           winget install OpenJS.NodeJS.LTS
goto :hold_error

:err_cargo
echo [ERROR] cargo was not found. Install Rustup, reopen the terminal, then rerun:
echo           winget install Rustlang.Rustup
goto :hold_error

:err_git
echo [ERROR] git was not found. Install Git, reopen the terminal, then rerun:
echo           winget install Git.Git
goto :hold_error

:err_vs
echo [ERROR] Visual Studio 2022 Build Tools were not found.
echo         Install them with the "Desktop development with C++" workload, then rerun:
echo           winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
goto :hold_error

:err_npm_install
echo [ERROR] npm install failed.
goto :hold_error

:err_engines
echo [ERROR] Speech engine setup failed. See the messages and the log file named above.
goto :hold_error

:err_python
echo [ERROR] Failed to prepare the build-only Python: %BUILD_PYTHON%
goto :hold_error

:err_ffmpeg
echo [ERROR] Failed to prepare LGPL ffmpeg.
goto :hold_error

:show_help
call :print_help
exit /b 0

:show_help_error
call :print_help
exit /b 2

:print_help
echo Usage: scripts\setup-dev.bat [--editor] [--skip-npm] [--skip-engines] [--skip-models] [--skip-ffmpeg] [--no-hold]
echo.
echo   --editor        Prepare only what the Editor edition needs (transcribe.cpp; no NeMo, no ffmpeg).
echo   --skip-npm      Do not run npm install.
echo   --skip-engines  Do not build transcribe.cpp / NeMo-Speech.cpp.
echo   --skip-models   Do not download models.
echo   --skip-ffmpeg   Do not fetch LGPL ffmpeg.
echo   --no-hold       Return immediately instead of waiting for Q after completion.
echo.
echo Prerequisites: Node.js LTS, Rustup, Git, Visual Studio 2022 Build Tools (C++), LunarG Vulkan SDK.
exit /b 0

:hold_error
if "%HOLD_ON_EXIT%"=="0" exit /b 1
echo.
echo Window is held because an error occurred.
echo Type Q and press Enter to close.
goto :hold_loop

:hold_success
if "%HOLD_ON_EXIT%"=="0" exit /b 0
echo.
echo Window is held for log review.
echo Type Q and press Enter to close.
goto :hold_loop

:hold_loop
set "_HOLD_INPUT="
set /p "_HOLD_INPUT=> "
if /I "%_HOLD_INPUT%"=="Q" exit /b 0
goto :hold_loop
