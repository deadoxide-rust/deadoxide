@echo off
rem Zomboid-rs launcher: builds (release) and opens the Rust client over your own Project Zomboid install in ..
rem   play.cmd                      opens the main menu, with the launcher's profile (profile-port)
rem   play.cmd --mute               the same with client options (they come before the default --cachedir)
rem   play.cmd 41_39                a bare map cell (cx_cy), or cellA:cellB for a rectangle of cells
rem   play.cmd save [folder]        start at the saved character position (default: the last isolated profile save)
rem   play.cmd shot out.png         headless screenshot of the spawn sample (writes screenshots\out.png)
rem Keys in the window: see docs/PORT.md (WASD move, mouse drag pan, wheel zoom, PageUp/PageDown floors).
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set "FIRST=%~1"
if not defined FIRST goto menu
if "%FIRST:~0,2%"=="--" goto menu
if /i "%FIRST%"=="shot" goto shot
if /i "%FIRST%"=="save" goto save
cargo run -q --release -p zomboid-client -- .. %FIRST%
goto :eof

:menu
cargo run -q --release -p zomboid-client -- .. --menu %* --cachedir profile-port
goto :eof

:shot
cargo run -q --release -p zomboid-client -- .. 32_45 --shot screenshots\%~2 -216704 639720 1.0 1920 1050 --player 8303.5 11689.5 --level 2 --lit-room
goto :eof

:save
set "SAVE=%~2"
if not defined SAVE for /d %%D in ("profile\Saves\Sandbox\*") do set "SAVE=%%D"
cargo run -q --release -p zomboid-client -- .. --save "%SAVE%"
