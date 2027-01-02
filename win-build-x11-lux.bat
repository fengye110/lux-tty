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

cargo build --locked -p tty-app
if errorlevel 1 exit /b 1

set "APP=%REPO%\target\debug\tty-app.exe"
if not exist "%APP%" (
    echo Build did not produce %APP%
    exit /b 1
)

copy /y "%APP%" "%REPO%\target\debug\lux.exe" >nul
copy /y "%APP%" "%~dp0lux.exe" >nul
if errorlevel 1 exit /b 1

echo.
echo Development build ready: %REPO%\target\debug\lux.exe
echo Copy: %~dp0lux.exe
endlocal
