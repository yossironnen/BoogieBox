@echo off
REM Runs the Build Server Rust Windows command workflow.
setlocal EnableDelayedExpansion

set RUN_SMOKE=0
set SKIP_INSTALLER=0
set SKIP_TESTS=0
set SKIP_MODEL_CACHE=0
set RUN_E2E=0

:ParseArgs
if "%~1"=="" goto ArgsDone
if /i "%~1"=="--smoke" set RUN_SMOKE=1
if /i "%~1"=="--no-installer" set SKIP_INSTALLER=1
if /i "%~1"=="--no-test" set SKIP_TESTS=1
if /i "%~1"=="--no-model-cache" set SKIP_MODEL_CACHE=1
if /i "%~1"=="--e2e" set RUN_E2E=1
shift
goto ParseArgs
:ArgsDone

echo.
echo  Building BoogieBox standalone server EXE (Rust)...
echo.

where cargo >nul 2>nul
IF ERRORLEVEL 1 (
  echo [ERROR] cargo ^(Rust toolchain^) is required on the build machine.
  echo         Install Rust from https://rustup.rs/ and ensure cargo is on PATH.
  goto :Fail
)

where node >nul 2>nul
IF ERRORLEVEL 1 (
  echo [ERROR] Node.js is required on the build machine to build the React client.
  echo         Install Node.js LTS from https://nodejs.org/
  goto :Fail
)

REM Reinstall root/client npm dependencies when missing or stale (e.g. package.json /
REM package-lock.json changed by a pull); see scripts\node-deps-stale.mjs.
for %%D in (. client) do (
  node scripts\node-deps-stale.mjs "%%D"
  IF ERRORLEVEL 1 (
    call npm.cmd --prefix "%%D" install
    IF ERRORLEVEL 1 (echo [ERROR] npm install failed in %%D & goto :Fail)
    node scripts\node-deps-stale.mjs --mark "%%D"
  )
)

if "%SKIP_TESTS%"=="1" (
  echo  [1/8] Skipping quality checks ^(--no-test^).
) ELSE (
  echo  [1/8] Running quality checks...
  call npm run lint
  IF ERRORLEVEL 1 (echo [ERROR] Lint and typecheck failed & goto :Fail)

  echo.
  echo  Running test suites ^(client + Rust^)...
  call npm test
  IF ERRORLEVEL 1 (echo [ERROR] Test suite failed & goto :Fail)

  call npm run security:semgrep
  IF ERRORLEVEL 1 (echo [ERROR] Semgrep security scan failed & goto :Fail)

  echo.
  echo  Running cargo audit...
  where cargo-audit >nul 2>nul
  IF ERRORLEVEL 1 (
    echo [INFO] cargo-audit not installed. Install with: cargo install cargo-audit
    echo        Continuing build without audit check...
  ) ELSE (
    pushd server-rs
    cargo audit
    IF ERRORLEVEL 1 (popd & echo [ERROR] Rust dependency advisory scan failed. Run 'npm run server-rs:audit' for details. & goto :Fail)
    popd
  )

  where cargo-llvm-cov >nul 2>nul
  IF ERRORLEVEL 1 (
    echo [INFO] cargo-llvm-cov not installed. Install with: cargo install cargo-llvm-cov ^&^& rustup component add llvm-tools-preview
    echo        ^(Only needed to run 'cargo llvm-cov' coverage reports locally -- not required to build or test.^)
  )
)

REM Debug incremental caches (from tests, clippy, dev runs) grow on every build and are never pruned.
if exist "server-rs\target\debug\incremental" (
  echo  Clearing Rust debug incremental cache...
  rmdir /s /q "server-rs\target\debug\incremental" 2>nul
)
for %%I in ("desktop\src-tauri\target\debug\incremental" "desktop\src-tauri\target\release\incremental") do (
  if exist "%%~I" (
    echo  Clearing desktop incremental cache %%~I...
    rmdir /s /q "%%~I" 2>nul
  )
)

echo.
echo  [2/8] Building React client...
call npm.cmd --prefix client run build
IF ERRORLEVEL 1 (echo [ERROR] Client build failed & goto :Fail)

echo.
echo  [3/8] Reading version...
set /p APP_VERSION=<"VERSION"
set "APP_VERSION=%APP_VERSION: =%"
IF NOT DEFINED APP_VERSION (echo [ERROR] Could not read version from VERSION file & goto :Fail)
echo  Version: %APP_VERSION%

echo.
echo  [4/8] Building Rust server release binary...
cargo build --release --manifest-path server-rs/Cargo.toml
IF ERRORLEVEL 1 (echo [ERROR] Rust server build failed & goto :Fail)

set RELEASE_NAME=boogiebox-%APP_VERSION%-win-rs
set DIST_DIR=Releases\%RELEASE_NAME%
set FFMPEG_CACHE_DIR=tools\ffmpeg
set FFMPEG_RELEASE_DIR=%DIST_DIR%\resources\ffmpeg
set WINSW_CACHE_EXE=tools\winsw\boogiebox-service.exe
set RUST_EXE=server-rs\target\release\boogiebox-server.exe
set RUST_TRAY_EXE=server-rs\target\release\boogiebox.exe

if not exist "%RUST_EXE%" (
  echo [ERROR] Rust build did not produce %RUST_EXE%
  goto :Fail
)

if not exist "%FFMPEG_CACHE_DIR%\ffmpeg.exe" (
  echo [ERROR] Missing %FFMPEG_CACHE_DIR%\ffmpeg.exe
  echo         Place ffmpeg.exe and ffprobe.exe in tools\ffmpeg\ before building.
  goto :Fail
)
if not exist "%FFMPEG_CACHE_DIR%\ffprobe.exe" (
  echo [ERROR] Missing %FFMPEG_CACHE_DIR%\ffprobe.exe
  goto :Fail
)

if not exist "%WINSW_CACHE_EXE%" (
  if "%SKIP_INSTALLER%"=="1" (
    echo [INFO] Missing %WINSW_CACHE_EXE% - WinSW wrapper will not be copied into this release-folder-only build.
  ) ELSE (
    echo [ERROR] Missing %WINSW_CACHE_EXE%
    echo         Download WinSW v2.12.0 x64, rename to boogiebox-service.exe, and place it in tools\winsw\.
    echo         Or run  build-server-rust.bat --no-installer  to skip the installer.
    goto :Fail
  )
)

echo.
echo  [5/8] Creating release folder: %DIST_DIR%\
if not exist "Releases" mkdir "Releases"
if exist "%DIST_DIR%" rmdir /s /q "%DIST_DIR%"
mkdir "%DIST_DIR%"
mkdir "%DIST_DIR%\client"
mkdir "%DIST_DIR%\resources"

echo.
echo  [6/8] Copying Rust server EXE...
copy /y "%RUST_EXE%" "%DIST_DIR%\boogiebox-server.exe" >nul
IF ERRORLEVEL 1 (echo [ERROR] Failed to copy Rust server EXE & goto :Fail)
copy /y "%RUST_TRAY_EXE%" "%DIST_DIR%\boogiebox.exe" >nul
IF ERRORLEVEL 1 (echo [ERROR] Failed to copy tray launcher EXE & goto :Fail)

echo  [7/8] Copying sidecars and assets...
xcopy /e /q "client\build" "%DIST_DIR%\client\build\" >nul
IF ERRORLEVEL 1 (echo [ERROR] Failed to copy client build & goto :Fail)

xcopy /e /q "%FFMPEG_CACHE_DIR%" "%FFMPEG_RELEASE_DIR%\" >nul
IF ERRORLEVEL 1 (echo [ERROR] Failed to copy FFmpeg binaries & goto :Fail)

if exist "%WINSW_CACHE_EXE%" (
  copy /y "%WINSW_CACHE_EXE%" "%DIST_DIR%\boogiebox-service.exe" >nul
  IF ERRORLEVEL 1 (echo [ERROR] Failed to copy WinSW service wrapper & goto :Fail)
  copy /y "installer\boogiebox-service.xml" "%DIST_DIR%\boogiebox-service.xml" >nul
  IF ERRORLEVEL 1 (echo [ERROR] Failed to copy WinSW service config & goto :Fail)
)

if exist "Services\boogiemix\python" (
  echo  Building madmom wheels for bundled installation...
  call Services\boogiemix\python\build-wheels.bat
  if errorlevel 1 (
    echo [WARN] madmom wheel build incomplete. Targets without MSVC Build Tools will lack neural beat tracking.
  )

  mkdir "%DIST_DIR%\resources\Services\boogiemix" >nul 2>nul
  robocopy "Services\boogiemix\python" "%DIST_DIR%\resources\Services\boogiemix\python" /e /xd ".venv" /nfl /ndl /njh /njs /np >nul
  IF ERRORLEVEL 8 (echo [ERROR] Failed to copy BoogieMix Python assets & goto :Fail)
)
if exist "%DIST_DIR%\resources\Services\boogiemix\python\.venv" rmdir /s /q "%DIST_DIR%\resources\Services\boogiemix\python\.venv"
REM The Deep Analysis 2.0 sound model is never shipped: BoogieMix setup downloads it. A manual bootstrap here may have put it in the source tree.
if exist "%DIST_DIR%\resources\Services\boogiemix\python\model-cache\torch\panns" rmdir /s /q "%DIST_DIR%\resources\Services\boogiemix\python\model-cache\torch\panns"
if "%SKIP_MODEL_CACHE%"=="1" (
  if exist "%DIST_DIR%\resources\Services\boogiemix\python\model-cache" (
    echo  Excluding Demucs model cache from release ^(--no-model-cache^) - BoogieMix setup will download models on first use instead.
    rmdir /s /q "%DIST_DIR%\resources\Services\boogiemix\python\model-cache"
  )
)

if exist "Services\boogiemix\ai" (
  mkdir "%DIST_DIR%\resources\Services\boogiemix" >nul 2>nul
  xcopy /e /q "Services\boogiemix\ai" "%DIST_DIR%\resources\Services\boogiemix\ai\" >nul
  IF ERRORLEVEL 1 (echo [ERROR] Failed to copy BoogieMix AI assets & goto :Fail)
)

echo.
echo  [8/8] Writing release metadata files...
(
  echo @echo off
  echo cd /d "%%~dp0"
  echo boogiebox-server.exe
) > "%DIST_DIR%\start.bat"

(
  echo # BoogieBox %APP_VERSION%
  echo.
  echo BoogieBox standalone server package for Windows.
  echo.
  echo ## Requirements
  echo.
  echo - Windows 10 or later
  echo - No Node.js or npm required
  echo - Bundled ffmpeg and ffprobe are included under resources\ffmpeg
  echo - Optional Windows service installation is available from the installer
  echo.
  echo ## Start
  echo.
  echo 1. Run **boogiebox.exe** ^(notification-area icon, no console window^), or **start.bat** / **boogiebox-server.exe** for a console
  echo 2. Open **http://localhost:3001** in your browser
  echo 3. On first launch, follow the setup wizard to choose the database folder and libraries
  echo.
  echo ## Windows service
  echo.
  echo The installer defaults to a generated local .\BoogieBoxService account for local folders.
  echo For UNC library shares, choose the existing-account option and use a Windows account
  echo that exists on the BoogieBox machine and can authenticate to the share.
  echo Grant the service account access to UNC libraries and to any external database,
  echo cache, or mix-output folder selected during setup.
  echo.
  echo ## Notes
  echo.
  echo The React client is served from client\build beside the executable.
  echo FFmpeg is resolved from resources\ffmpeg before PATH.
  echo The first-run database locator is written to ProgramData for installed packages
  echo unless BOOGIEBOX_CONFIG_PATH or BOOGIEBOX_CONFIG_DIR is set.
  echo Experimental BoogieMix Python assets may be included under resources\Services,
  echo but Python runtime provisioning remains separate from the standard server package.
) > "%DIST_DIR%\README.md"

(
  echo # Third-Party Notices
  echo.
  echo ## Rust Runtime Crates
  echo.
  echo This BoogieBox release is built with Rust and links these third-party crates:
  echo   axum, tokio, rusqlite, serde, serde_json, reqwest, tower-http, tracing,
  echo   uuid, image, pbkdf2, sha2, hex, base64, rand, socket2, thiserror, time,
  echo   tokio-util, axum-extra, sha1, tower.
  echo.
  echo SQLite is bundled via rusqlite with the "bundled" feature. SQLite is public domain.
  echo See server-rs/Cargo.lock and each crate's upstream repository LICENSE file for terms.
  echo.
  echo ## FFmpeg
  echo.
  echo This BoogieBox release bundles FFmpeg and FFprobe under resources\ffmpeg.
  echo Keep the license and notice files from the selected FFmpeg distribution in
  echo tools\ffmpeg so they are copied into the release beside the binaries.
  echo Verify the selected FFmpeg build license terms before distributing this package.
  echo.
  echo ## WinSW
  echo.
  echo The optional service wrapper boogiebox-service.exe is WinSW v2.12.0 x64.
  echo WinSW is MIT licensed. See https://github.com/winsw/winsw for terms.
  echo.
  echo ## BoogieMix Python Components
  echo.
  echo BoogieMix deep analysis is optional. Its Python files are under resources\Services\boogiemix\python.
  echo.
  echo ### Included in this release
  echo.
  echo - madmom 0.16.1 wheel: code under a BSD licence. Its model files, madmom/models, are licensed
  echo   Creative Commons Attribution-NonCommercial-ShareAlike 4.0 and must not be used for commercial
  echo   purposes. https://github.com/CPJKU/madmom
  echo - diffq 0.2.4 wheel: Creative Commons Attribution-NonCommercial 4.0, non-commercial use only.
  echo   https://github.com/facebookresearch/diffq
  echo - Demucs htdemucs pretrained models in model-cache, unless the release was built with
  echo   --no-model-cache: published by Meta with Demucs, which is released under the MIT licence.
  echo   https://github.com/facebookresearch/demucs
  echo - panns_cnn14.py, the Deep Analysis 2.0 sound model network: adapted from PANNs by Qiuqiang Kong,
  echo   MIT licence, Copyright 2018-2020 Qiuqiang Kong; the licence text is at the top of the file.
  echo   https://github.com/qiuqiangkong/audioset_tagging_cnn
  echo.
  echo ### Installed by BoogieMix setup
  echo.
  echo BoogieMix setup downloads these onto this machine from the Python package index, the PyTorch
  echo package index, nuget.org and Zenodo; they are not part of this release. Each package's licence
  echo files are in the setup's Python environment, site-packages.
  echo.
  echo - PANNs CNN14 pretrained weights, Cnn14_mAP=0.431.pth, the Deep Analysis 2.0 sound model:
  echo   Qiuqiang Kong, Yin Cao, Turab Iqbal, Yuxuan Wang, Wenwu Wang and Mark D. Plumbley, "PANNs:
  echo   Large-Scale Pretrained Audio Neural Networks for Audio Pattern Recognition", arXiv:1912.10211.
  echo   Downloaded from Zenodo, https://zenodo.org/records/3987831, and used unmodified. Licensed
  echo   Creative Commons Attribution 4.0 International: https://creativecommons.org/licenses/by/4.0/
  echo - Python runtime: Python Software Foundation License.
  echo - PyTorch, torchaudio: BSD-3-Clause / BSD-style.
  echo - Demucs, dora-search, julius, openunmix, einops, submitit, audioread, mido, PyYAML, filelock,
  echo   platformdirs, charset-normalizer, urllib3, pip, setuptools, wheel: MIT. cffi: MIT-0.
  echo - numpy, scipy, scikit-learn, joblib, threadpoolctl, numba, soundfile, pooch, lazy-loader,
  echo   networkx, sympy, mpmath, fsspec, idna, Jinja2, MarkupSafe, omegaconf, antlr4-python3-runtime,
  echo   cloudpickle, colorama, decorator, pycparser: BSD licences.
  echo - librosa: ISC. treetable: Unlicense. typing_extensions: PSF-2.0.
  echo - msgpack, requests, retrying, Cython: Apache-2.0. packaging: Apache-2.0 or BSD-2-Clause.
  echo   llvmlite: BSD-2-Clause and Apache-2.0 with LLVM exception.
  echo - certifi: MPL-2.0. tqdm: MPL-2.0 and MIT.
  echo - soxr: LGPL-2.1-or-later. lameenc: LGPL-3.0-or-later. soundfile bundles libsndfile: LGPL-2.1.
  echo - numpy and scipy bundle OpenBLAS: BSD-3-Clause.
  echo - diffq and madmom as above, including their non-commercial terms.
) > "%DIST_DIR%\THIRD_PARTY_NOTICES.md"

set "SETUP_NAME_SUFFIX="
set "ISCC_MODEL_CACHE_DEFINE="
if "%SKIP_MODEL_CACHE%"=="1" (
  set "SETUP_NAME_SUFFIX=-nomodels"
  set "ISCC_MODEL_CACHE_DEFINE=/DNoModelCache=1"
)

if "%SKIP_INSTALLER%"=="1" (
  echo.
  echo  Skipping Windows installer ^(--no-installer^).
) ELSE (
  echo.
  echo  Building Windows installer...
  call :ResolveIscc
  IF DEFINED ISCC_EXE (
    "!ISCC_EXE!" /DAppVersion=%APP_VERSION% "/DReleaseDir=%CD%\%DIST_DIR%" %ISCC_MODEL_CACHE_DEFINE% installer\boogiebox-server.iss
    IF ERRORLEVEL 1 (
      echo [WARN] Installer build failed - release folder %DIST_DIR%\ is still usable directly.
    ) ELSE (
      echo  Installer: Releases\boogiebox-%APP_VERSION%-win%SETUP_NAME_SUFFIX%-setup.exe
    )
  ) ELSE (
    echo  [INFO] Inno Setup ^(iscc^) not found - skipping installer.
    echo         Install from https://jrsoftware.org/isinfo.php to enable .exe installer builds.
    echo         The release folder %DIST_DIR%\ is ready to use without an installer.
  )
)

echo.
echo  =================================================================
echo   Rust build complete: %DIST_DIR%\
echo   Run start.bat or boogiebox-server.exe
echo  =================================================================
echo.

if "%RUN_SMOKE%"=="1" call :SmokeTest
IF ERRORLEVEL 1 exit /b %ERRORLEVEL%
if "%RUN_E2E%"=="1" call :E2ETest
exit /b %ERRORLEVEL%

:Fail
REM Every failure in the main body jumps here. An exit /b inside a parenthesized
REM block that ran "call npm" can leave cmd /c reporting exit code 0 (npm.cmd
REM ends with a goto trick), so build failures looked like successes to callers.
exit /b 1

:ResolveIscc
set ISCC_EXE=
where iscc >nul 2>nul && set ISCC_EXE=iscc
REM Inno Setup 7's winget package (JRSoftware.InnoSetup.7) installs per-user under
REM LocalAppData\Programs by default, unlike Inno Setup 6 which installed machine-wide
REM under Program Files (x86) - check both scopes.
IF NOT DEFINED ISCC_EXE (
  IF EXIST "!LocalAppData!\Programs\Inno Setup 7\iscc.exe" set "ISCC_EXE=!LocalAppData!\Programs\Inno Setup 7\iscc.exe"
)
IF NOT DEFINED ISCC_EXE (
  IF EXIST "!ProgramFiles(x86)!\Inno Setup 7\iscc.exe" set "ISCC_EXE=!ProgramFiles(x86)!\Inno Setup 7\iscc.exe"
)
IF NOT DEFINED ISCC_EXE (
  IF EXIST "!ProgramFiles!\Inno Setup 7\iscc.exe" set "ISCC_EXE=!ProgramFiles!\Inno Setup 7\iscc.exe"
)
IF NOT DEFINED ISCC_EXE (
  IF EXIST "!ProgramFiles(x86)!\Inno Setup 6\iscc.exe" set "ISCC_EXE=!ProgramFiles(x86)!\Inno Setup 6\iscc.exe"
)
IF NOT DEFINED ISCC_EXE (
  IF EXIST "!ProgramFiles!\Inno Setup 6\iscc.exe" set "ISCC_EXE=!ProgramFiles!\Inno Setup 6\iscc.exe"
)
exit /b 0

:E2ETest
echo.
echo  Running UI release suite (Playwright) against %DIST_DIR%\ ...
call npx.cmd playwright install chromium
IF ERRORLEVEL 1 (echo [ERROR] Could not install the Playwright Chromium browser & exit /b 1)
set "BOOGIEBOX_E2E_SERVER_EXE=%CD%\%DIST_DIR%\boogiebox-server.exe"
call npm.cmd run e2e
IF ERRORLEVEL 1 (
  echo [ERROR] UI release suite failed. Run 'npm run e2e:report' for screenshots, videos and traces.
  exit /b 1
)
echo  UI release suite passed.
exit /b 0

:SmokeTest
echo.
echo  Running Rust server smoke test...
set SMOKE_PORT=3199
set SMOKE_CONFIG_DIR=%DIST_DIR%\.smoke-config
if exist "%SMOKE_CONFIG_DIR%" rmdir /s /q "%SMOKE_CONFIG_DIR%"
mkdir "%SMOKE_CONFIG_DIR%"

powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $env:PORT='%SMOKE_PORT%'; $env:BOOGIEBOX_CONFIG_DIR=(Resolve-Path '%SMOKE_CONFIG_DIR%').Path; $exe=(Resolve-Path '%DIST_DIR%\boogiebox-server.exe').Path; $work=(Resolve-Path '%DIST_DIR%').Path; $stdout=Join-Path $work 'smoke-stdout.log'; $stderr=Join-Path $work 'smoke-stderr.log'; Remove-Item $stdout,$stderr -Force -ErrorAction SilentlyContinue; $p=Start-Process -FilePath $exe -WorkingDirectory $work -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru; try { $deadline=(Get-Date).AddSeconds(45); do { Start-Sleep -Milliseconds 500; if ($p.HasExited) { $out=(Get-Content $stdout,$stderr -Raw -ErrorAction SilentlyContinue) -join \"`n\"; throw \"boogiebox-server.exe exited before health check`n$out\" }; try { $status=Invoke-RestMethod -Uri 'http://127.0.0.1:%SMOKE_PORT%/api/system/status' -TimeoutSec 2; if ($status.server -eq 'boogiebox') { Write-Host 'Rust smoke test passed'; exit 0 } } catch { } } while ((Get-Date) -lt $deadline); $out=(Get-Content $stdout,$stderr -Raw -ErrorAction SilentlyContinue) -join \"`n\"; throw \"Timed out waiting for /api/system/status`n$out\" } finally { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force } }"
IF ERRORLEVEL 1 (
  echo [ERROR] Rust server smoke test failed.
  exit /b 1
)

echo  Rust server smoke test passed.
exit /b 0
