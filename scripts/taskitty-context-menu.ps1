# Installs/removes the per-user Windows Explorer context menu:
#
#   Taskitty >
#       Open in Taskitty
#
# The menu appears for:
#   - All files
#   - All folders
#
# The parent uses the Taskitty icon.
# The child uses the standard Windows folder icon.
#
# No administrator privileges required.
# Does not change default file associations.

param(
    [Parameter(Position = 0)]
    [ValidateSet("install", "uninstall", "install-protocol", "uninstall-protocol")]
    [string]$Action = "install",

    [Parameter(Position = 1)]
    [string]$TaskittyExe
)

$ErrorActionPreference = "Stop"

$classesPath = "Software\Classes"
$menuName = "Taskitty"
$commandName = "OpenInTaskitty"
$protocolName = "taskitty"

# Standard Windows folder icon.
$folderIcon = "$env:SystemRoot\System32\imageres.dll,-100"

function Get-RegistryInstallDirs {
    # Taskitty's installer registers a standard Uninstall entry; its InstallLocation
    # (or the DisplayIcon folder) is where taskitty.exe lives, so an installed build is
    # found wherever it lives - even before the app has ever been started.
    $result = New-Object System.Collections.Generic.List[string]
    foreach ($hive in @([Microsoft.Win32.RegistryHive]::CurrentUser, [Microsoft.Win32.RegistryHive]::LocalMachine)) {
        $subpaths = @("SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall")
        if ($hive -eq [Microsoft.Win32.RegistryHive]::LocalMachine) {
            $subpaths += "SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\Uninstall"
        }
        foreach ($sub in $subpaths) {
            $root = $null
            try {
                $root = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, [Microsoft.Win32.RegistryView]::Default)
                $uninstall = $null
                try { $uninstall = $root.OpenSubKey($sub) } catch {}
                if (-not $uninstall) { continue }
                foreach ($name in @($uninstall.GetSubKeyNames())) {
                    $child = $null
                    try {
                        $child = $uninstall.OpenSubKey($name)
                        $displayName = [string]$child.GetValue("DisplayName")
                        if (-not ($displayName -match "Taskitty")) { continue }
                        $dir = ([string]$child.GetValue("InstallLocation")).Trim()
                        if (-not $dir) {
                            $icon = ([string]$child.GetValue("DisplayIcon")).Trim()
                            if ($icon) { $dir = Split-Path $icon -Parent }
                        }
                        if ($dir) {
                            $dir = $dir.TrimEnd('\')
                            if (-not $result.Contains($dir)) { $result.Add($dir) }
                        }
                    } catch {} finally {
                        if ($child) { $child.Dispose() }
                    }
                }
            } catch {} finally {
                if ($root) { $root.Dispose() }
            }
        }
    }
    return $result.ToArray()
}

function Resolve-TaskittyExe {
    param([string]$Candidate)

    # Resolution order: explicit argument, TASKITTY_APP_EXE, the path recorded by the desktop app at
    # startup (%APPDATA%\taskitty\taskitty-exe-path), Taskitty's installer registry entry (installed
    # builds are found wherever they live even before first run), then next to this script and one
    # folder up (portable layout). A stale/missing source is skipped, the search continues.
    if (-not $Candidate) {
        $Candidate = $env:TASKITTY_APP_EXE
    }

    if (-not $Candidate) {
        $appData = $env:APPDATA

        if (-not $appData) {
            $appData = [Environment]::GetFolderPath(
                [Environment+SpecialFolder]::ApplicationData
            )
        }

        $savedExe = Join-Path $appData "taskitty\taskitty-exe-path"

        if (Test-Path $savedExe -PathType Leaf) {
            $Candidate = (Get-Content $savedExe -Raw).Trim()
        }
    }

    # A folder candidate is accepted only if it actually contains taskitty.exe.
    if ($Candidate -and (Test-Path $Candidate -PathType Container)) {
        $folderExe = Join-Path $Candidate "taskitty.exe"
        if (Test-Path $folderExe -PathType Leaf) {
            $Candidate = $folderExe
        } else {
            $Candidate = ""
        }
    }

    if ($Candidate -and (Test-Path $Candidate -PathType Leaf)) {
        return (Resolve-Path $Candidate).Path
    }

    foreach ($dir in @(Get-RegistryInstallDirs)) {
        $exeInDir = Join-Path $dir "taskitty.exe"
        if (Test-Path $exeInDir -PathType Leaf) {
            return (Resolve-Path $exeInDir).Path
        }
    }

    foreach ($dir in @($PSScriptRoot, $(Split-Path -Parent $PSScriptRoot))) {
        if (-not $dir) { continue }
        $exeInDir = Join-Path $dir "taskitty.exe"
        if (Test-Path $exeInDir -PathType Leaf) {
            return (Resolve-Path $exeInDir).Path
        }
    }

    throw "Could not locate taskitty.exe. Start Taskitty once, set TASKITTY_APP_EXE, or pass its path explicitly."
}

function Remove-Key {
    param(
        [Microsoft.Win32.RegistryKey]$Root,
        [string]$Path
    )

    try {
        $Root.DeleteSubKeyTree($Path, $false)
    }
    catch [System.ArgumentException] {
        # Key does not exist.
    }
}

function Set-StringValue {
    param(
        [Microsoft.Win32.RegistryKey]$Key,
        [string]$Name,
        [string]$Value
    )

    $Key.SetValue(
        $Name,
        $Value,
        [Microsoft.Win32.RegistryValueKind]::String
    )
}

$root = [Microsoft.Win32.RegistryKey]::OpenBaseKey(
    [Microsoft.Win32.RegistryHive]::CurrentUser,
    [Microsoft.Win32.RegistryView]::Default
)

try {
    # -----------------------------------------------------------------------
    # `taskitty://task/<id>` URI protocol (per user, no default associations).
    # -----------------------------------------------------------------------

    if ($Action -eq "uninstall-protocol") {
        Remove-Key $root "$classesPath\$protocolName"
        Write-Output "Removed the Taskitty URL protocol handler."
        exit 0
    }

    if ($Action -eq "install-protocol") {
        $exe = Resolve-TaskittyExe $TaskittyExe
        $protocol = $root.CreateSubKey("$classesPath\$protocolName")
        try {
            Set-StringValue $protocol "" "URL:Taskitty Protocol"
            Set-StringValue $protocol "URL Protocol" ""
            Set-StringValue $protocol "DefaultIcon" $exe
            $command = $protocol.CreateSubKey("shell\open\command")
            try {
                # Windows supplies the complete URI as one argument. Taskitty
                # accepts only taskitty://task/<positive decimal id>.
                Set-StringValue $command "" ('"{0}" "%1"' -f $exe)
            }
            finally {
                $command.Dispose()
            }
        }
        finally {
            $protocol.Dispose()
        }
        Write-Output "Installed the per-user taskitty:// URL protocol handler."
        exit 0
    }

    # -----------------------------------------------------------------------
    # Uninstall
    # -----------------------------------------------------------------------

    if ($Action -eq "uninstall") {
        Remove-Key $root "$classesPath\*\shell\$menuName"
        Remove-Key $root "$classesPath\Directory\shell\$menuName"

        Write-Output "Removed 'Taskitty' from Explorer context menus."
        exit 0
    }

    # -----------------------------------------------------------------------
    # Resolve Taskitty executable.
    # -----------------------------------------------------------------------

    $exe = Resolve-TaskittyExe $TaskittyExe

    # -----------------------------------------------------------------------
    # Install for:
    #
    #   - All files
    #   - All folders
    # -----------------------------------------------------------------------

    foreach ($basePath in @(
        "$classesPath\*\shell\$menuName",
        "$classesPath\Directory\shell\$menuName"
    )) {
        # ---------------------------------------------------------------
        # Taskitty parent menu
        # ---------------------------------------------------------------

        $menu = $root.CreateSubKey($basePath)

        try {
            Set-StringValue $menu "SubCommands" ""
            Set-StringValue $menu "MUIVerb" "Taskitty"
            Set-StringValue $menu "Icon" $exe

            # -----------------------------------------------------------
            # Taskitty > Open in Taskitty
            # -----------------------------------------------------------

            $child = $menu.CreateSubKey("shell\$commandName")

            try {
                Set-StringValue $child "MUIVerb" "Open in Taskitty"
                Set-StringValue $child "Icon" $folderIcon

                # Actual command.
                $command = $child.CreateSubKey("command")

                try {
                    Set-StringValue $command "" ('"{0}" "%1"' -f $exe)
                }
                finally {
                    $command.Dispose()
                }
            }
            finally {
                $child.Dispose()
            }
        }
        finally {
            $menu.Dispose()
        }
    }

    Write-Output "Installed 'Taskitty > Open in Taskitty' for all files and folders."
}
finally {
    $root.Dispose()
}
