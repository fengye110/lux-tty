@echo off
setlocal
if not defined CARGO_HOME set "CARGO_HOME=%USERPROFILE%\.cargo"
set "PATH=%CARGO_HOME%\bin;%PATH%"
set "REPO=%~dp0"
if "%REPO:~-1%"=="\" set "REPO=%REPO:~0,-1%"
set "X11_URL=http://192.168.91.75:8080/other/temp/lux-x11.zip"
set "X11_DIR=%REPO%\target"
set "X11_ZIP=%X11_DIR%\lux-x11.zip"
set "LUX_X11=%X11_DIR%\lux-x11.tar.gz"
set "OUT_DIR=%REPO%\target\lux-release"

cd /d "%REPO%" || exit /b 1

if not exist "%X11_DIR%" mkdir "%X11_DIR%"
if errorlevel 1 exit /b 1

if not exist "%LUX_X11%" (
    if not exist "%X11_ZIP%" (
        echo Downloading x11 bundle...
        powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference = 'Stop'; Invoke-WebRequest -UseBasicParsing -Uri $env:X11_URL -OutFile $env:X11_ZIP"
        if errorlevel 1 (
            echo Failed to download x11.
            exit /b 1
        )
    )
    echo Extracting x11 bundle...
    powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference = 'Stop'; Expand-Archive -LiteralPath $env:X11_ZIP -DestinationPath $env:X11_DIR -Force"
    if errorlevel 1 (
        echo Failed to extract x11.
        exit /b 1
    )
)

if not exist "%LUX_X11%" (
    echo x11 bundle not found: %LUX_X11%
    exit /b 1
)

echo Building release...
cargo build --release --locked -p tty-app -p tty-release
if errorlevel 1 exit /b 1

set "APP=%REPO%\target\release\tty-app.exe"
if not exist "%APP%" (
    echo Build did not produce %APP%
    exit /b 1
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\check-program.ps1" "%APP%"
if errorlevel 1 (
    echo Release program check failed.
    exit /b 1
)

if exist "%OUT_DIR%" rmdir /s /q "%OUT_DIR%"
if exist "%OUT_DIR%" (
    echo Failed to clear %OUT_DIR%
    exit /b 1
)

"%REPO%\target\release\tty-release.exe" prepare "%APP%" "%OUT_DIR%"
if errorlevel 1 exit /b 1

copy /y "%REPO%\LICENSE" "%OUT_DIR%\LICENSE" >nul
if errorlevel 1 exit /b 1
copy /y "%REPO%\THIRD-PARTY.md" "%OUT_DIR%\THIRD-PARTY.md" >nul
if errorlevel 1 exit /b 1

set "VERSION="
for /f "usebackq tokens=1,2 delims== " %%A in ("%OUT_DIR%\update.toml") do (
    if "%%A"=="version" set "VERSION=%%B"
)
if not defined VERSION (
    echo Version not found in %OUT_DIR%\update.toml
    exit /b 1
)

set "ISCC="
if exist "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" set "ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe"
if not defined ISCC if exist "%ProgramFiles%\Inno Setup 6\ISCC.exe" set "ISCC=%ProgramFiles%\Inno Setup 6\ISCC.exe"
if not defined ISCC if exist "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" set "ISCC=%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe"
if not defined ISCC for /f "delims=" %%I in ('where ISCC.exe 2^>nul') do if not defined ISCC set "ISCC=%%I"
if not defined ISCC (
    echo Inno Setup 6 not found. Install it from https://jrsoftware.org/isdl.php
    exit /b 1
)

echo Building installer...
"%ISCC%" /Qp "/DVersion=%VERSION%" "/DSource=%OUT_DIR%" "%REPO%\installer\lux.iss"
if errorlevel 1 (
    echo Failed to build installer.
    exit /b 1
)

if not exist "%OUT_DIR%\Lux-Setup.exe" (
    echo Installer was not produced: %OUT_DIR%\Lux-Setup.exe
    exit /b 1
)

copy /y "%OUT_DIR%\Lux.exe" "%REPO%\lux.exe" >nul
if errorlevel 1 exit /b 1
copy /y "%OUT_DIR%\Lux-Setup.exe" "%REPO%\lux-setup.exe" >nul
if errorlevel 1 exit /b 1

echo.
echo Release build ready: %REPO%\target\release\tty-app.exe
echo Release folder: %OUT_DIR%
echo Copy: %REPO%\lux.exe
echo Copy: %REPO%\lux-setup.exe
endlocal
