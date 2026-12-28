[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Gui,
    [Parameter(Mandatory)][string]$Gray,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Release
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = [IO.Path]::GetFullPath((Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) '..\..'))
$outFull = [IO.Path]::GetFullPath($Out)
$stage = Join-Path ([IO.Path]::GetTempPath()) ('gray-gui-pkg-' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null

try {
    Copy-Item -LiteralPath $Gui -Destination (Join-Path $stage 'gray-gui.exe')
    Copy-Item -LiteralPath $Gray -Destination (Join-Path $stage 'gray.exe')
    Copy-Item -LiteralPath (Join-Path $root 'dist\desktop\install.ps1') -Destination (Join-Path $stage 'install.ps1')
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE')
    Copy-Item -LiteralPath (Join-Path $root 'THIRD_PARTY_NOTICES.md') -Destination (Join-Path $stage 'THIRD_PARTY_NOTICES.md')
    [IO.File]::WriteAllText((Join-Path $stage 'release'), "$Release`n", [Text.Encoding]::ASCII)

    if (Test-Path -LiteralPath $outFull) { Remove-Item -LiteralPath $outFull -Force }
    Push-Location $stage
    try {
        Compress-Archive -Path * -DestinationPath $outFull
    } finally {
        Pop-Location
    }
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}
