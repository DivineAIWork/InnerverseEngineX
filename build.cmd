@echo off
rem Makes the Windows installer of EngineX. A double click is enough, and build.sh explains the options.
setlocal
set "BASH=%ProgramFiles%\Git\bin\bash.exe"
if not exist "%BASH%" set "BASH=%LocalAppData%\Programs\Git\bin\bash.exe"
if not exist "%BASH%" for /f "delims=" %%G in (where git 2^>nul) do if exist "%%~dpG..\bin\bash.exe" set "BASH=%%~dpG..\bin\bash.exe"
if not exist "%BASH%" (
  echo Install Git for Windows from https://git-scm.com first.
  set "CODE=1"
  goto end
)
"%BASH%" "%~dp0build.sh" %*
set "CODE=%ERRORLEVEL%"
:end
rem The window of a double click stays open, so that the result can be read.
echo %cmdcmdline% | find /i "%~nx0" >nul && if "%~1"=="" pause
exit /b %CODE%
