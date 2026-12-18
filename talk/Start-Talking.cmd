@echo off
setlocal
set "V=%LOCALAPPDATA%\hekaton-talk\venv"
if exist "%V%\ready" goto run
echo Setting up Hekaton Talk. This happens once and downloads a few Python packages.
rem The last one found wins. The speech packages have no build for Python 3.15 yet.
set "PY="
for %%P in (3.11 3.14 3.12 3.13) do py -%%P -c "" >nul 2>&1 && set "PY=%%P"
if not defined PY goto nopython
echo Using Python %PY%.
py -%PY% -m venv --clear "%V%" || goto failed
"%V%\Scripts\python.exe" -m pip install -q --disable-pip-version-check -r "%~dp0requirements.txt" || goto failed
echo ok> "%V%\ready"
:run
start "" "%V%\Scripts\pythonw.exe" "%~dp0talk.py" %*
exit /b 0
:nopython
echo Hekaton Talk needs Python 3.11, 3.12, 3.13 or 3.14 from python.org. It does not work with 3.15 yet.
goto stop
:failed
echo Setup did not finish. The reason is above. Check your connection, then open this file again.
:stop
pause
exit /b 1
