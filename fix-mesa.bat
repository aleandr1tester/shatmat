@echo off
chcp 65001 >nul
setlocal EnableExtensions
cd /d "%~dp0"

rem ShatMat: fix-mesa.bat - software OpenGL (Mesa) for old video cards.
rem Downloads opengl32.dll and libgallium_wgl.dll next to shatmat.exe.
rem Source: https://github.com/pal1000/mesa-dist-win/releases

set "MESA_VER=26.3.2"
set "MESA_URL=https://github.com/pal1000/mesa-dist-win/releases/download/%MESA_VER%/mesa3d-%MESA_VER%-release-msvc.7z"
set "MESA_ARC=%TEMP%\shatmat-mesa-%MESA_VER%.7z"
set "MESA_DIR=%TEMP%\shatmat-mesa-%MESA_VER%"

echo.
echo  ShatMat - программный OpenGL для старых видеокарт
echo  ==================================================
echo.

if exist "%~dp0opengl32.dll" if exist "%~dp0libgallium_wgl.dll" goto already

echo  Скачиваю Mesa %MESA_VER% - около 63 МБ, с GitHub.
echo  Подождите, это может занять несколько минут...
echo.

where curl.exe >nul 2>nul
if errorlevel 1 goto dl_ps
curl.exe -L --fail --retry 3 --retry-delay 2 -o "%MESA_ARC%" "%MESA_URL%"
if errorlevel 1 goto dl_ps
goto dl_done

:dl_ps
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ProgressPreference='SilentlyContinue'; try { Invoke-WebRequest -Uri '%MESA_URL%' -OutFile '%MESA_ARC%' -UseBasicParsing } catch { exit 1 }"
if errorlevel 1 goto dl_fail

:dl_done
echo.
echo  Распаковываю opengl32.dll и libgallium_wgl.dll...
if exist "%MESA_DIR%" rmdir /s /q "%MESA_DIR%"
mkdir "%MESA_DIR%"
tar.exe -xf "%MESA_ARC%" -C "%MESA_DIR%" x64/opengl32.dll x64/libgallium_wgl.dll
if errorlevel 1 goto tar_fail
copy /Y "%MESA_DIR%\x64\opengl32.dll" "%~dp0opengl32.dll" >nul
if errorlevel 1 goto copy_fail
copy /Y "%MESA_DIR%\x64\libgallium_wgl.dll" "%~dp0libgallium_wgl.dll" >nul
if errorlevel 1 goto copy_fail
del /q "%MESA_ARC%" >nul 2>nul
rmdir /s /q "%MESA_DIR%" >nul 2>nul

echo.
echo  Готово! Рядом с shatmat.exe лежат opengl32.dll и libgallium_wgl.dll.
echo  Теперь запустите shatmat.exe.
echo.
pause
exit /b 0

:already
echo  opengl32.dll и libgallium_wgl.dll уже лежат рядом с shatmat.exe.
echo  Запустите shatmat.exe.
echo.
pause
exit /b 0

:dl_fail
echo.
echo  Не удалось скачать Mesa. Проверьте, что есть интернет, и запустите fix-mesa.bat ещё раз.
echo  Вручную: %MESA_URL%
echo  взять из папки x64 файлы opengl32.dll и libgallium_wgl.dll.
echo.
pause
exit /b 1

:tar_fail
echo.
echo  Не удалось распаковать архив. Возможно, в Windows нет tar.exe.
echo  Вручную: %MESA_URL%
echo  положить в папку игры x64\opengl32.dll и x64\libgallium_wgl.dll.
echo.
pause
exit /b 1

:copy_fail
echo.
echo  Не удалось скопировать DLL рядом с shatmat.exe.
echo  Проверьте, что папка игры не защищена от записи.
echo.
pause
exit /b 1