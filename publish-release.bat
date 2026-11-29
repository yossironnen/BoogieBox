@echo off
:: Publishes an already-built release to GitHub Releases (see scripts\publish-release.mjs).
:: Usage: publish-release.bat ^<version^> [--dry-run] [--yes] [--no-linux] [--require-signed] [--allow-dirty] [--no-store]
setlocal
cd /d "%~dp0"
node scripts\publish-release.mjs %*
exit /b %ERRORLEVEL%
