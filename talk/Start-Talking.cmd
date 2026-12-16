@echo off
setlocal
set "V=%LOCALAPPDATA%\hekaton-talk\venv"
if not exist "%V%\Scripts\pythonw.exe" (
  echo Setting up Hekaton Talk. This happens once and downloads a few Python packages.
  py -3 -m venv "%V%" || goto failed
)
if not exist "%V%\ready" (
  "%V%\Scripts\python.exe" -m pip install -q -r "%~dp0requirements.txt" || goto failed
  echo ok> "%V%\ready"
)
start "" "%V%\Scripts\pythonw.exe" "%~dp0talk.py" %*
exit /b 0
:failed
echo Setup did not finish. You need Python 3.11 or later from python.org, and a connection.
pause
exit /b 1
