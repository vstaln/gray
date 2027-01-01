[CmdletBinding()]
param(
    [switch]$Remove,
    [string]$InstallDir = $env:GRAY_INSTALL_DIR,
    [switch]$NoPath
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($env:OS -ne 'Windows_NT') { throw 'This installer requires Windows.' }

if (-not $InstallDir) {
    if (-not $env:LOCALAPPDATA) { throw 'LOCALAPPDATA is missing; pass -InstallDir.' }
    $InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\gray\bin'
}
$dest = [IO.Path]::GetFullPath($InstallDir)
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Gray.lnk'

if ($Remove) {
    foreach ($name in @('gray-gui.exe', 'gray-gui.exe.old', 'release', 'install-gui.ps1')) {
        $target = Join-Path $dest $name
        if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue }
    }
    if (Test-Path -LiteralPath $shortcut) { Remove-Item -LiteralPath $shortcut -Force -ErrorAction SilentlyContinue }
    $scheme = 'HKCU:\Software\Classes\gray'
    if (Test-Path -LiteralPath $scheme) { Remove-Item -LiteralPath $scheme -Recurse -Force -ErrorAction SilentlyContinue }
    Write-Host "Removed the Gray desktop app. $dest\gray.exe and your chats in $env:USERPROFILE\.gray were kept."
    return
}

function Place-Binary([string]$Source, [string]$Target) {
    $stage = "$Target.new"
    $backup = "$Target.old"
    Copy-Item -LiteralPath $Source -Destination $stage -Force
    if (Test-Path -LiteralPath $Target) {
        Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
        Move-Item -LiteralPath $Target -Destination $backup -Force
        try {
            Move-Item -LiteralPath $stage -Destination $Target -Force
        } catch {
            Move-Item -LiteralPath $backup -Destination $Target -Force -ErrorAction SilentlyContinue
            Remove-Item -LiteralPath $stage -Force -ErrorAction SilentlyContinue
            throw
        }
        Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
    } else {
        Move-Item -LiteralPath $stage -Destination $Target -Force
    }
}

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
[IO.Directory]::CreateDirectory($dest) | Out-Null
Place-Binary (Join-Path $here 'gray.exe') (Join-Path $dest 'gray.exe')
Place-Binary (Join-Path $here 'gray-gui.exe') (Join-Path $dest 'gray-gui.exe')
foreach ($file in @('release', 'LICENSE', 'THIRD_PARTY_NOTICES.md')) {
    $src = Join-Path $here $file
    if (Test-Path -LiteralPath $src) {
        Copy-Item -LiteralPath $src -Destination (Join-Path $dest $file) -Force
    }
}
$selfDest = Join-Path $dest 'install-gui.ps1'
if ([IO.Path]::GetFullPath($MyInvocation.MyCommand.Path) -ne $selfDest) {
    Copy-Item -LiteralPath $MyInvocation.MyCommand.Path -Destination $selfDest -Force
}

if (-not $NoPath) {
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $current) { $current = '' }
    $wanted = $dest.TrimEnd('\', '/')
    $has = $false
    foreach ($entry in ($current -split ';')) {
        if ([string]::Equals($entry.Trim().Trim('"').TrimEnd('\', '/'), $wanted, [StringComparison]::OrdinalIgnoreCase)) {
            $has = $true
            break
        }
    }
    if (-not $has) {
        $next = if ([string]::IsNullOrEmpty($current)) { $dest } else { $current.TrimEnd(';') + ';' + $dest }
        [Environment]::SetEnvironmentVariable('Path', $next, 'User')
    }
}

try {
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($shortcut)
    $link.TargetPath = Join-Path $dest 'gray-gui.exe'
    $link.WorkingDirectory = if ($env:USERPROFILE) { $env:USERPROFILE } else { $dest }
    $link.Description = 'Gray'
    $link.Save()
} catch {
    Write-Warning "Could not create Start Menu shortcut: $_"
}

Write-Host "Installed Gray to $dest. Open Gray from the Start Menu or run gray-gui."
Write-Host "To remove it: powershell -File `"$selfDest`" -Remove"
