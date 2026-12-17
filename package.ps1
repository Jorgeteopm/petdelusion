# Compila la version final y arma la carpeta lista para copiar a otra PC.
# Con -Rapido compila antes, a cambio de un .exe menos optimizado.
param(
    [string]$Destination = (Join-Path $PSScriptRoot '..\DesktopPet'),
    [switch]$Rapido
)
$Perfil = if ($Rapido) { 'rapido' } else { 'release' }
$ErrorActionPreference = 'Stop'

Push-Location $PSScriptRoot
try {
    cargo build --profile $Perfil
    if ($LASTEXITCODE -ne 0) { throw 'La compilacion fallo.' }

    New-Item -ItemType Directory -Force $Destination | Out-Null
    Copy-Item target\$Perfil\desktop-pet.exe (Join-Path $Destination 'DesktopPet.exe') -Force
    # /E agrega y actualiza, pero no borra lo que se haya importado en el destino.
    # `voices` solo sirve para crear las frases; la app no la usa.
    robocopy assets (Join-Path $Destination 'assets') /E /XF 'bashful(1).vrma' '*.blend*' /XD (Join-Path $PSScriptRoot 'assets\voices') /NJH /NJS /NP /NDL /NFL
    if ($LASTEXITCODE -ge 8) { throw 'No se pudieron copiar los personajes o las animaciones.' }
    $global:LASTEXITCODE = 0
}
finally { Pop-Location }