@echo off
cd /d "%~dp0"

set PY=py
where py >nul 2>nul || set PY=python

echo Closing any running AppleMusicCord (so files are not locked)...
taskkill /F /IM AppleMusicCord.exe >nul 2>nul
taskkill /F /IM AppleMusicCord_Setup_v1.0.exe >nul 2>nul
timeout /t 1 >nul

echo Installing dependencies...
%PY% -m pip install -r requirements.txt pyinstaller

echo Cleaning old build...
if exist "dist\AppleMusicCord" rmdir /s /q "dist\AppleMusicCord"
if exist "dist\AppleMusicCord_Setup_v1.0.exe" del /q "dist\AppleMusicCord_Setup_v1.0.exe"

echo Building AppleMusicCord.exe (folder build, reliable WebView2)...
%PY% -m PyInstaller --onedir --noconsole --icon icon_main.ico --version-file version_info.txt --collect-all webview --add-data "logo.svg;." --add-data "applemusiccord_installer.svg;." --add-data "icon_installer.ico;." --name AppleMusicCord applemusiccord.py

echo Building the single installer (AppleMusicCord_Setup_v1.0.exe, custom setup GUI)...
%PY% -m PyInstaller --onefile --noconsole --icon icon_installer.ico --version-file version_info.txt --collect-all webview --add-data "dist\AppleMusicCord;app" --add-data "logo.svg;." --add-data "applemusiccord_installer.svg;." --add-data "icon_installer.ico;." --name AppleMusicCord_Setup_v1.0 applemusiccord.py

echo.
if exist "dist\AppleMusicCord_Setup_v1.0.exe" (
    echo Done! Single installer: dist\AppleMusicCord_Setup_v1.0.exe
    explorer "dist"
) else (
    echo Build failed - scroll up for the error.
)
pause
