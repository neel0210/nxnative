@echo off
rem Builds win\dist\nxnative-builder\nxnative-builder.exe -- see build_exe.ps1 and win\README.md ("Windows executable").
rem Usage: build_exe.bat [-Clean] [-Python C:\Path\To\python.exe]
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build_exe.ps1" %*
exit /b %ERRORLEVEL%
