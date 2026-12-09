@echo off
rem Runs cargo inside the MSVC developer environment. Only needed when
rem sherpa-rs-sys (re)generates its bindings (first build / after cargo
rem clean): libclang needs the MSVC + Windows SDK headers on INCLUDE.
rem Usage:  cargo-msvc.cmd build --release
setlocal
for /f "usebackq tokens=*" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSDIR=%%i"
if not defined VSDIR (
  echo Visual Studio C++ build tools not found. Install "Desktop development with C++" / VS Build Tools.
  exit /b 1
)
call "%VSDIR%\VC\Auxiliary\Build\vcvars64.bat" >nul
if not defined LIBCLANG_PATH if exist "%ProgramFiles%\LLVM\bin\libclang.dll" set "LIBCLANG_PATH=%ProgramFiles%\LLVM\bin"
cargo %*
