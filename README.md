# Desktop Pet

Una mascota para el escritorio de Windows: muestra personajes `.vrm` sobre tus
ventanas, sin bordes ni fondo, y los anima con archivos `.vrma`.

Hecha en Rust con [Bevy](https://bevy.org) y
[bevy_vrm1](https://github.com/not-elm/bevy_vrm1).

## Uso

1. Descarga el `.zip` de la última versión y descomprímelo.
2. Copia uno o más personajes en `assets\models` y, si quieres, animaciones en
   `assets\animations`.
3. Abre `DesktopPet.exe`.

| Acción | Resultado |
| --- | --- |
| Arrastrar | Mueve al personaje |
| Rueda del mouse | Cambia su tamaño |
| Clic derecho | Personajes, animaciones, importar, iniciar con Windows y salir |
| Soltar un `.vrma` encima | Importa la animación |
| `Esc` | Cierra la app |

Cada pocos minutos da un paseo por la pantalla. Si nadie interactúa con él durante
un rato, empieza a cambiar de animación al azar cada 40 segundos. Ambas cosas se
pueden apagar desde el menú.

En reposo sigue el cursor con la mirada por todo el escritorio. **Forzar reposo**, en
el menú, lo deja así en su sitio hasta que se desactive o se elija una animación.

Un personaje puede tener su propia carpeta, `assets\models\<personaje>`, con su `.vrm`
y las animaciones `.vrma` que solo sirven para él. Si una se llama `idle` o
`<personaje>_idle`, será su pose de reposo.

Una animación puede tener sonido de fondo: basta con poner junto a ella un audio con
el mismo nombre (`baile.vrma` y `baile.mp3`) o darle su propia carpeta,
`assets\animations\<animación>`, con el `.vrma` y un audio. Sirven `.mp3`, `.m4a`,
`.ogg`, `.flac` y `.wav`. El volumen de la música y el de las frases se eligen en el
menú **Volumen**.

También puede hablar: si hay audios `.wav` (PCM de 16 bits) en
`assets\phrases\<personaje>`, dice uno al azar cada cierto tiempo.

Los clics fuera de la silueta pasan a la ventana de atrás. La app recuerda el
personaje, la animación, el tamaño y la posición.

## Requisitos

- Windows 10 u 11 de 64 bits con DirectX 12.
- Modelos en formato **VRM 1.0**; los VRM 0.x no son compatibles.

El programa no incluye personajes ni animaciones. Usa solo archivos cuya licencia
te lo permita.

## Desarrollo

Requiere Rust y las herramientas de C++ de Visual Studio.

```powershell
cargo run                  # último personaje usado
cargo run -- nombre baile  # assets\models\nombre.vrm con assets\animations\baile.vrma
cargo test
.\package.ps1              # compila la versión final en ..\DesktopPet
```
