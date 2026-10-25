<#
.SYNOPSIS
  Puts the `taskitty` command on your user PATH (card 274).

.DESCRIPTION
  Copies the Taskitty CLI clients (taskitty.bat / taskitty.ps1 /
  taskitty-launcher.cjs / taskitty.sh) into a stable per-user folder,
  %LOCALAPPDATA%\Taskitty\bin, and adds that folder to the *user* PATH, so
  `taskitty start-api`, `taskitty boards`, ... work from any directory.

  The clients find taskitty-api.exe through %APPDATA%\taskitty\api-server-path,
  which the desktop app writes whenever it starts the API, so the copies need
  no further configuration. Re-run after updating to refresh the copies.

  Only the current user's PATH is changed (no administrator rights needed).
  Open a new terminal afterwards for the change to apply.

.PARAMETER Uninstall
  Removes the folder from the user PATH and deletes the copied clients.

.EXAMPLE
  npm run taskitty:install-path
  powershell -ExecutionPolicy Bypass -File scripts\install-taskitty-path.ps1 -Uninstall
#>
param([switch]$Uninstall)

$ErrorActionPreference = "Stop"
$binDir = Join-Path $env:LOCALAPPDATA "Taskitty\bin"
$clients = @("taskitty.bat", "taskitty.ps1", "taskitty-launcher.cjs", "taskitty.sh")

function Get-UserPathEntries {
    $current = [Environment]::GetEnvironmentVariable("Path", "User")
    if ([string]::IsNullOrWhiteSpace($current)) { return @() }
    return @($current -split ";" | Where-Object { $_ -ne "" })
}

function Set-UserPathEntries([string[]]$entries) {
    # SetEnvironmentVariable(..., "User") also broadcasts WM_SETTINGCHANGE.
    [Environment]::SetEnvironmentVariable("Path", ($entries -join ";"), "User")
}

$entries = Get-UserPathEntries
$isListed = $entries | Where-Object { $_.TrimEnd("\") -ieq $binDir.TrimEnd("\") }

if ($Uninstall) {
    if ($isListed) {
        Set-UserPathEntries ($entries | Where-Object { $_.TrimEnd("\") -ine $binDir.TrimEnd("\") })
        Write-Host "Removed $binDir from your user PATH."
    }
    if (Test-Path $binDir) {
        foreach ($name in $clients) { Remove-Item (Join-Path $binDir $name) -ErrorAction SilentlyContinue }
        Write-Host "Removed the Taskitty CLI copies from $binDir."
    }
    exit 0
}

# Source: the built release folder when present, else the Taskitty skill scripts.
$repo = Split-Path -Parent $PSScriptRoot
$sources = @(
    (Join-Path $repo "target\release"),
    (Join-Path $repo ".agents\skills\taskitty\scripts"),
    (Join-Path (Split-Path -Parent $repo) ".agents\skills\taskitty\scripts"),
    (Join-Path $HOME ".agents\skills\taskitty\scripts")
)
$source = $sources | Where-Object { Test-Path (Join-Path $_ "taskitty.bat") } | Select-Object -First 1
if (-not $source) {
    throw "Taskitty CLI scripts not found. Checked:`n  $($sources -join "`n  ")"
}

New-Item -ItemType Directory -Force -Path $binDir | Out-Null
foreach ($name in $clients) {
    $file = Join-Path $source $name
    if (Test-Path $file) { Copy-Item $file -Destination $binDir -Force }
}
Write-Host "Copied the Taskitty CLI from $source to $binDir."

if ($isListed) {
    Write-Host "$binDir is already on your user PATH."
} else {
    Set-UserPathEntries (@($entries) + $binDir)
    Write-Host "Added $binDir to your user PATH. Open a new terminal, then run: taskitty status"
}
