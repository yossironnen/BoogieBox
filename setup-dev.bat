@echo off
REM Runs the Setup Dev Windows command workflow.
setlocal EnableExtensions EnableDelayedExpansion

pushd "%~dp0" >nul

echo BoogieBox development environment setup
echo.
echo Press Enter to accept the default answer for each prompt.
echo.

call :require_windows
REM Launched from PowerShell 7, PSModulePath points at PS7 modules that Windows PowerShell 5.1
REM cannot load (Get-FileHash, Expand-Archive...). Unset, 5.1 rebuilds its own default.
set "PSModulePath="
call :refresh_path

call :ensure_git
if errorlevel 1 exit /b 1

call :ensure_vscode
if errorlevel 1 exit /b 1

call :ask "Install or update Node.js 22+ with winget" Y
if errorlevel 2 (
    call :install_winget "OpenJS.NodeJS.LTS" "Node.js LTS"
    if errorlevel 1 exit /b 1
)

call :ask "Install or update Rust via rustup with winget" Y
if errorlevel 2 (
    call :install_winget "Rustlang.Rustup" "Rustup"
    if errorlevel 1 exit /b 1
)

call :ask "Install Microsoft C++ Build Tools with winget" Y
if errorlevel 2 (
    call :install_build_tools
    if errorlevel 1 exit /b 1
)

call :ask "Install WebView2 Runtime with winget" Y
if errorlevel 2 (
    call :install_winget "Microsoft.EdgeWebView2Runtime" "Microsoft Edge WebView2 Runtime"
    if errorlevel 1 exit /b 1
)

call :ask "Install Python 3.12 with winget" Y
if errorlevel 2 (
    call :install_winget "Python.Python.3.12" "Python 3.12"
    if errorlevel 1 exit /b 1
)

call :ask "Install Inno Setup 7 with winget" Y
if errorlevel 2 (
    call :install_winget "JRSoftware.InnoSetup.7" "Inno Setup 7"
    if errorlevel 1 exit /b 1
)

call :ask "Install Semgrep with Python pip" Y
if errorlevel 2 (
    call :install_semgrep
    if errorlevel 1 exit /b 1
)

call :ask "Install or update the Rust stable MSVC toolchain" Y
if errorlevel 2 (
    call :configure_rust
    if errorlevel 1 exit /b 1
)

call :ask "Install cargo-audit (Rust dependency security scan used by the builds)" Y
if errorlevel 2 (
    call :install_cargo_audit
    if errorlevel 1 exit /b 1
)

call :ask "Download the Rust crates pinned in server-rs and desktop Cargo.lock" Y
if errorlevel 2 (
    call :fetch_rust_crates
    if errorlevel 1 exit /b 1
)

call :ask "Install root, client, and desktop npm dependencies" Y
if errorlevel 2 (
    call :install_npm
    if errorlevel 1 exit /b 1
)

call :ask "Download pinned FFmpeg and FFprobe into tools\ffmpeg" Y
if errorlevel 2 (
    call :download_ffmpeg
    if errorlevel 1 exit /b 1
)

call :ask "Download WinSW service wrapper into tools\winsw" Y
if errorlevel 2 (
    call :download_winsw
    if errorlevel 1 exit /b 1
)

call :ask "Create dev.config template if missing" Y
if errorlevel 2 (
    call :create_dev_config
    if errorlevel 1 exit /b 1
)

call :ask "Set BOOGIEBOX_FFMPEG_DIR for this user to tools\ffmpeg" Y
if errorlevel 2 (
    call :set_ffmpeg_env
    if errorlevel 1 exit /b 1
)

call :ask "Verify installed development tools" Y
if errorlevel 2 (
    call :verify_tools
    if errorlevel 1 exit /b 1
)

echo.
echo Setup complete.
popd >nul
exit /b 0

:require_windows
if /i "%OS%"=="Windows_NT" exit /b 0
echo [ERROR] This setup script is Windows-only.
exit /b 1

:ask
set "QUESTION=%~1"
set "DEFAULT=%~2"
set "ANSWER="
set /p "ANSWER=%QUESTION%? [Y/n] "
if "%ANSWER%"=="" set "ANSWER=%DEFAULT%"
if /i "%ANSWER%"=="Y" exit /b 2
if /i "%ANSWER%"=="YES" exit /b 2
echo Skipped.
exit /b 0

:need_winget
where winget >nul 2>&1
if errorlevel 1 (
    echo [ERROR] winget is required for this step. Install App Installer from Microsoft Store, then rerun.
    exit /b 1
)
exit /b 0

:ensure_git
where git >nul 2>&1
if not errorlevel 1 (
    git --version 2>nul
    exit /b 0
)
call :ask "Install Git with winget" Y
if errorlevel 2 (
    call :install_winget "Git.Git" "Git"
    if errorlevel 1 exit /b 1
)
exit /b 0

:ensure_vscode
where code >nul 2>&1
if not errorlevel 1 (
    echo VS Code already installed:
    where code
    exit /b 0
)
call :ask "Install Visual Studio Code with winget" Y
if errorlevel 2 (
    call :install_winget "Microsoft.VisualStudioCode" "Visual Studio Code"
    if errorlevel 1 exit /b 1
)
exit /b 0

:install_winget
call :need_winget
if errorlevel 1 exit /b 1
echo Installing %~2...
winget install --id "%~1" --exact --source winget --accept-package-agreements --accept-source-agreements
if errorlevel 1 (
    echo [ERROR] Failed to install %~2.
    exit /b 1
)
call :refresh_path
exit /b 0

:refresh_path
REM winget installs update the registry PATH, not this session's: reload it so later steps find the new tools.
set "NEW_PATH="
for /f "usebackq delims=" %%P in (`%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -Command "[Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')"`) do set "NEW_PATH=%%P"
if defined NEW_PATH set "PATH=%NEW_PATH%"
set "NEW_PATH="
if exist "%USERPROFILE%\.cargo\bin\rustup.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
exit /b 0

:install_build_tools
call :need_winget
if errorlevel 1 exit /b 1
echo Installing Microsoft C++ Build Tools...
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --source winget --accept-package-agreements --accept-source-agreements --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
if errorlevel 1 (
    echo [ERROR] Failed to install Microsoft C++ Build Tools.
    exit /b 1
)
exit /b 0

:install_semgrep
rem Resolve a real interpreter: a fresh winget install is not on this session's PATH,
rem and "python" may be the Microsoft Store stub in WindowsApps.
set "PY_EXE="
for %%V in (314 313 312) do (
    if not defined PY_EXE if exist "%LOCALAPPDATA%\Programs\Python\Python%%V\python.exe" set "PY_EXE=%LOCALAPPDATA%\Programs\Python\Python%%V\python.exe"
    if not defined PY_EXE if exist "%ProgramFiles%\Python%%V\python.exe" set "PY_EXE=%ProgramFiles%\Python%%V\python.exe"
)
if not defined PY_EXE (
    python -c "import sys" >nul 2>&1 && set "PY_EXE=python"
)
if not defined PY_EXE (
    echo [ERROR] Python is not available. Install Python first, then rerun this step.
    exit /b 1
)
echo Using Python: %PY_EXE%
"%PY_EXE%" -m pip install --user --upgrade pip semgrep
if errorlevel 1 (
    echo [ERROR] Failed to install Semgrep.
    exit /b 1
)
exit /b 0

:configure_rust
where rustup >nul 2>&1
if errorlevel 1 (
    echo [ERROR] rustup is not available. Install Rust first, then rerun this step.
    exit /b 1
)
rustup default stable-msvc
if errorlevel 1 exit /b 1
REM An installed stable toolchain stays at its old version until updated; the desktop crates need Rust 1.97+.
rustup update stable
if errorlevel 1 exit /b 1
rustup component add rustfmt clippy
if errorlevel 1 exit /b 1
exit /b 0

:install_cargo_audit
where cargo >nul 2>&1
if errorlevel 1 (
    echo [ERROR] cargo is not available. Install Rust first, then open a new terminal and rerun.
    exit /b 1
)
REM Without it build-server-rust.bat skips the advisory scan, so a vulnerable crate goes unnoticed.
REM --locked builds it with its own pinned dependencies; reinstalling updates an older copy.
cargo install cargo-audit --locked
if errorlevel 1 exit /b 1
exit /b 0

:fetch_rust_crates
where cargo >nul 2>&1
if errorlevel 1 (
    echo [ERROR] cargo is not available. Install Rust first, then open a new terminal and rerun.
    exit /b 1
)
REM --locked: exactly the versions in Cargo.lock (security fixes included), and fail if the lock file is out of date.
cargo fetch --locked --manifest-path server-rs\Cargo.toml
if errorlevel 1 exit /b 1
if exist desktop\src-tauri\Cargo.toml (
    cargo fetch --locked --manifest-path desktop\src-tauri\Cargo.toml
    if errorlevel 1 exit /b 1
)
exit /b 0

:install_npm
where npm >nul 2>&1
if errorlevel 1 (
    echo [ERROR] npm is not available. Install Node.js first, then open a new terminal and rerun.
    exit /b 1
)
call :ensure_node_version
if errorlevel 1 exit /b 1
call npm install
if errorlevel 1 exit /b 1
call npm --prefix client install
if errorlevel 1 exit /b 1
if exist desktop\package.json (
    call npm --prefix desktop install
    if errorlevel 1 exit /b 1
)
exit /b 0

:ensure_node_version
where node >nul 2>&1
if errorlevel 1 (
    echo [ERROR] Node.js is not available. Install Node.js 22+ first, then open a new terminal and rerun.
    exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$v=(node --version).TrimStart('v');" ^
  "$p=$v.Split('.');" ^
  "$major=[int]$p[0]; $minor=[int]$p[1];" ^
  "if (($major -eq 20 -and $minor -ge 19) -or ($major -eq 22 -and $minor -ge 12) -or ($major -ge 23)) { exit 0 }" ^
  "Write-Host ('[ERROR] Node.js ' + $v + ' is too old. BoogieBox dev dependencies now require Node 20.19+, 22.12+, or newer.'); exit 1"
if errorlevel 1 exit /b 1
exit /b 0

:download_ffmpeg
REM Pinned to Gyan's FFmpeg 8.1.2 essentials build; verified against its published
REM SHA-256 so a corrupted/tampered download fails loudly. Fetched from Gyan's GitHub
REM release (GyanD/codexffmpeg), which keeps old versions; gyan.dev only hosts the latest.
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference='Stop';" ^
  "$dir=Join-Path $PWD 'tools\ffmpeg'; New-Item -ItemType Directory -Force $dir | Out-Null;" ^
  "$zip=Join-Path $env:TEMP 'boogiebox-ffmpeg-8.1.2-essentials.zip';" ^
  "$url='https://github.com/GyanD/codexffmpeg/releases/download/8.1.2/ffmpeg-8.1.2-essentials_build.zip';" ^
  "$expectedSha256='db580001caa24ac104c8cb856cd113a87b0a443f7bdf47d8c12b1d740584a2ec';" ^
  "Invoke-WebRequest -Uri $url -OutFile $zip;" ^
  "$actualSha256=(Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower();" ^
  "if ($actualSha256 -ne $expectedSha256) { Remove-Item -LiteralPath $zip -Force; throw \"FFmpeg archive checksum mismatch (expected $expectedSha256, got $actualSha256)\" }" ^
  "$extract=Join-Path $env:TEMP ('boogiebox-ffmpeg-' + [guid]::NewGuid()); New-Item -ItemType Directory -Force $extract | Out-Null;" ^
  "Expand-Archive -LiteralPath $zip -DestinationPath $extract -Force;" ^
  "$root=Get-ChildItem -LiteralPath $extract -Directory | Select-Object -First 1;" ^
  "Copy-Item -LiteralPath (Join-Path $root.FullName 'bin\ffmpeg.exe') -Destination (Join-Path $dir 'ffmpeg.exe') -Force;" ^
  "Copy-Item -LiteralPath (Join-Path $root.FullName 'bin\ffprobe.exe') -Destination (Join-Path $dir 'ffprobe.exe') -Force;" ^
  "$license=Get-ChildItem -LiteralPath $root.FullName -File | Where-Object { $_.Name -match 'license|copying|notice' };" ^
  "$license | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $dir $_.Name) -Force };" ^
  "Remove-Item -LiteralPath $extract -Recurse -Force; Remove-Item -LiteralPath $zip -Force"
if errorlevel 1 (
    echo [ERROR] Failed to download FFmpeg.
    exit /b 1
)
tools\ffmpeg\ffmpeg.exe -version | findstr /b "ffmpeg version" >nul
if errorlevel 1 (
    echo [ERROR] Downloaded ffmpeg.exe failed to execute.
    exit /b 1
)
tools\ffmpeg\ffprobe.exe -version | findstr /b "ffprobe version" >nul
if errorlevel 1 (
    echo [ERROR] Downloaded ffprobe.exe failed to execute.
    exit /b 1
)
exit /b 0

:download_winsw
REM Pinned to WinSW v2.12.0 x64 and verified against its SHA-256 (computed from
REM the release asset) so a corrupted/tampered download fails loudly.
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference='Stop';" ^
  "$dir=Join-Path $PWD 'tools\winsw'; New-Item -ItemType Directory -Force $dir | Out-Null;" ^
  "$out=Join-Path $dir 'boogiebox-service.exe';" ^
  "$url='https://github.com/winsw/winsw/releases/download/v2.12.0/WinSW-x64.exe';" ^
  "$expectedSha256='05b82d46ad331cc16bdc00de5c6332c1ef818df8ceefcd49c726553209b3a0da';" ^
  "Invoke-WebRequest -Uri $url -OutFile $out;" ^
  "$actualSha256=(Get-FileHash -LiteralPath $out -Algorithm SHA256).Hash.ToLower();" ^
  "if ($actualSha256 -ne $expectedSha256) { Remove-Item -LiteralPath $out -Force; throw \"WinSW checksum mismatch (expected $expectedSha256, got $actualSha256)\" }"
if errorlevel 1 (
    echo [ERROR] Failed to download WinSW.
    exit /b 1
)
exit /b 0

:create_dev_config
if exist dev.config (
    echo dev.config already exists.
    exit /b 0
)
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$json=[ordered]@{integrations=[ordered]@{discogsToken='';spotifyClientId='';spotifyClientSecret=''}} | ConvertTo-Json -Depth 4;" ^
  "Set-Content -LiteralPath 'dev.config' -Value $json -Encoding UTF8"
if errorlevel 1 (
    echo [ERROR] Failed to create dev.config.
    exit /b 1
)
exit /b 0

:set_ffmpeg_env
set "FFMPEG_DIR=%CD%\tools\ffmpeg"
setx BOOGIEBOX_FFMPEG_DIR "%FFMPEG_DIR%"
if errorlevel 1 exit /b 1
set "BOOGIEBOX_FFMPEG_DIR=%FFMPEG_DIR%"
exit /b 0

:verify_tools
echo.
echo Versions:
where node >nul 2>&1 && node --version
where npm >nul 2>&1 && npm --version
where git >nul 2>&1 && git --version
where code >nul 2>&1 && where code
where cargo >nul 2>&1 && cargo --version
where rustup >nul 2>&1 && rustup --version
where cargo-audit >nul 2>&1 && cargo audit --version
where python >nul 2>&1 && python --version
where semgrep >nul 2>&1 && semgrep --version
if exist tools\ffmpeg\ffmpeg.exe tools\ffmpeg\ffmpeg.exe -version | findstr /b "ffmpeg version"
if exist tools\ffmpeg\ffprobe.exe tools\ffmpeg\ffprobe.exe -version | findstr /b "ffprobe version"
if exist tools\winsw\boogiebox-service.exe echo WinSW: tools\winsw\boogiebox-service.exe
exit /b 0
