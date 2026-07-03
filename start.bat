@echo off
cd /d "%~dp0"

rem pick python launcher
set PY=py
where py >nul 2>nul || set PY=python

rem install dependencies if missing
%PY% -c "import pypresence, requests, winrt.windows.media.control" >nul 2>nul
if errorlevel 1 (
    echo First run: installing dependencies...
    %PY% -m pip install -r requirements.txt
)

%PY% applemusiccord.py --run
pause
