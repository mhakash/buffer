# Builds a release and installs (or updates) Buffer for the current user, then relaunches it.
# Windows counterpart of scripts/install.sh: no admin needed. The exe goes to
# %LOCALAPPDATA%\Programs\Buffer, with a Start menu shortcut (pin it to the taskbar from there;
# the pin survives updates). Data in %APPDATA%\Buffer is untouched.
#
#   pwsh scripts\install.ps1            # build, install, relaunch
#   pwsh scripts\install.ps1 -NoBuild   # install the existing target\release\buffer.exe
#   pwsh scripts\install.ps1 -NoLaunch
param([switch]$NoBuild, [switch]$NoLaunch)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

$AppName = 'Buffer'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $NoBuild) {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
}
$built = Resolve-Path 'target\release\buffer.exe'

$dest = Join-Path $env:LOCALAPPDATA "Programs\$AppName"
$exe = Join-Path $dest 'buffer.exe'
New-Item -ItemType Directory -Force $dest | Out-Null

# Quit the installed copy (it saves its window state on close), then make sure it's gone.
$running = Get-Process buffer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }
if ($running) {
    Write-Output "quitting running $AppName..."
    $running | ForEach-Object { [void]$_.CloseMainWindow() }
    $running | ForEach-Object { if (-not $_.WaitForExit(5000)) { $_.Kill() } }
}

Copy-Item $built $exe -Force

# Start menu shortcut (search "Buffer"; right-click → Pin to taskbar).
$programs = [Environment]::GetFolderPath('Programs')
$lnk = Join-Path $programs "$AppName.lnk"
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($lnk)
$shortcut.TargetPath = $exe
$shortcut.WorkingDirectory = $dest
$shortcut.IconLocation = "$exe,0"
$shortcut.Description = 'Tasks, notes and focus'
$shortcut.Save()

# buffer:// links: Windows runs `buffer.exe open <link>`, which hands it to the running app.
$proto = 'HKCU:\Software\Classes\buffer'
New-Item -Force "$proto\shell\open\command" | Out-Null
Set-ItemProperty $proto '(Default)' 'URL:Buffer link'
Set-ItemProperty $proto 'URL Protocol' ''
New-Item -Force "$proto\DefaultIcon" | Out-Null
Set-ItemProperty "$proto\DefaultIcon" '(Default)' "`"$exe`",0"
Set-ItemProperty "$proto\shell\open\command" '(Default)' "`"$exe`" open `"%1`""

Write-Output "installed $exe (v$version)"
Write-Output "Start menu: $lnk"
if (-not $NoLaunch) { Start-Process $exe -WorkingDirectory $dest }
