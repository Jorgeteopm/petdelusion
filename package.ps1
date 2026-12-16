# Compila la version final y arma la carpeta lista para copiar a otra PC.
param([string]$Destination = (Join-Path $PSScriptRoot '..\DesktopPet'))
$ErrorActionPreference = 'Stop'

Push-Location $PSScriptRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'La compilacion fallo.' }

    New-Item -ItemType Directory -Force $Destination | Out-Null
    Copy-Item target\release\desktop-pet.exe (Join-Path $Destination 'DesktopPet.exe') -Force
    # /MIR deja la carpeta de destino igual a la de origen.
    robocopy assets (Join-Path $Destination 'assets') /MIR /XF 'bashful(1).vrma' /NJH /NJS /NP /NDL /NFL
    if ($LASTEXITCODE -ge 8) { throw 'No se pudieron copiar los personajes o las animaciones.' }
    $global:LASTEXITCODE = 0
}
finally { Pop-Location }