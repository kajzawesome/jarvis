<#
Creates Jarvis shortcuts for the release build (src-tauri\target\release\jarvis.exe):
  - Desktop "Jarvis"            : starts Jarvis
  - Desktop + Start menu
    "Jarvis Start-Stop"         : starts Jarvis if it's off, quits it cleanly
                                  if it's on. Global hotkey Ctrl+Alt+Shift+J
                                  (works even while Jarvis is off).
It also pins Jarvis's tray icon next to the clock (instead of under the ^),
if Windows has already seen the icon - run Jarvis once first.

Build first, from src-tauri\ in PowerShell:
  cmd /c ".\cargo-msvc.cmd build --release"
Then:
  powershell -ExecutionPolicy Bypass -File scripts\create-desktop-shortcut.ps1

Safe to re-run any time.
#>
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'src-tauri\target\release\jarvis.exe'
if (-not (Test-Path $exe)) {
  Write-Output "jarvis.exe not found at $exe - build it first: cd src-tauri; cmd /c "".\cargo-msvc.cmd build --release"""
  exit 1
}
$shell = New-Object -ComObject WScript.Shell
function New-JarvisLink($path, $arguments, $hotkey, $desc) {
  $lnk = $shell.CreateShortcut($path)
  $lnk.TargetPath = $exe
  $lnk.Arguments = $arguments
  $lnk.WorkingDirectory = $root
  $lnk.IconLocation = "$exe,0"
  $lnk.Description = $desc
  if ($hotkey) { $lnk.Hotkey = $hotkey }
  $lnk.Save()
  Write-Output "Created $path"
}
$desktop = [Environment]::GetFolderPath('Desktop')
$startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Jarvis'
New-Item -ItemType Directory -Force $startMenu | Out-Null

New-JarvisLink (Join-Path $desktop 'Jarvis.lnk') '' $null 'J.A.R.V.I.S.'
# The hotkey lives on the Start-menu copy only (two links with the same
# hotkey conflict); the desktop copy is for clicking.
New-JarvisLink (Join-Path $startMenu 'Jarvis Start-Stop.lnk') '--toggle' 'Ctrl+Alt+Shift+J' 'Start or stop Jarvis'
New-JarvisLink (Join-Path $desktop 'Jarvis Start-Stop.lnk') '--toggle' $null 'Start or stop Jarvis'

# Windows 11: promote the tray icon out of the overflow (^) menu.
$pinned = $false
Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue | ForEach-Object {
  $p = Get-ItemProperty $_.PSPath
  if ($p.ExecutablePath -and $p.ExecutablePath -like '*\jarvis.exe') {
    Set-ItemProperty $_.PSPath -Name IsPromoted -Value 1 -Type DWord
    $pinned = $true
  }
}
if ($pinned) { Write-Output 'Pinned the Jarvis tray icon next to the clock.' }
else { Write-Output 'Tray icon not registered yet - start Jarvis once, then re-run this to pin it.' }
