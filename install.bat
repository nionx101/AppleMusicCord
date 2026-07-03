@echo off
echo Installing dependencies...
py -m pip install -r "%~dp0requirements.txt"
if errorlevel 1 python -m pip install -r "%~dp0requirements.txt"
echo.
echo Done! Now edit config.json (see README.md), then run start.bat
pause
