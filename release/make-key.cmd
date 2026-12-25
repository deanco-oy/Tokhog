@echo off
setlocal
title Tokhog signing key
rem Makes the key that signs Tokhog's releases. Once, by the owner only.
rem minisign.exe must lie next to this file. The key goes to a folder of its own,
rem and to the clipboard, so that the owner can paste it into GitHub.
set "keys=%USERPROFILE%\Tokhog-key"
if exist "%keys%\tokhog.key" goto paste
if not exist "%~dp0minisign.exe" (
    echo minisign.exe is missing next to this file.
    goto bad
)
if not exist "%keys%" mkdir "%keys%"
"%~dp0minisign.exe" -G -W -p "%keys%\tokhog.pub" -s "%keys%\tokhog.key" -c "Tokhog signing key" >nul
if errorlevel 1 goto bad
if not exist "%keys%\tokhog.key" goto bad
copy /y "%keys%\tokhog.pub" "%~dp0tokhog.pub" >nul
if errorlevel 1 goto bad

:paste
clip < "%keys%\tokhog.key"
if errorlevel 1 goto bad
start "" "https://github.com/deanco-oy/Tokhog/settings/secrets/actions/new"
echo Your key is ready and copied. GitHub opens in your browser now.
echo.
echo   1. Be signed in as deanco-oy. GitHub may ask for a code.
echo   2. Name:    TOKHOG_SIGNING_KEY
echo   3. Secret:  click into the big box and press Ctrl+V
echo   4. Click "Add secret".
echo.
echo Never paste the key anywhere else, and do not send it to anyone.
echo.
echo When GitHub has saved it, press a key here. That empties the clipboard.
pause >nul
type nul | clip
echo.
echo Last step: copy the file tokhog.key to a USB stick or your password manager.
echo It is in %keys%
echo If it gets lost, people have to download the next version by hand.
echo.
pause
exit /b 0

:bad
echo.
echo That did not work. Nothing was sent anywhere. Please note what it says above.
pause
exit /b 1
