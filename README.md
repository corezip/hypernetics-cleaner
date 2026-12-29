<div align="center">

<img src="crates/app/assets/icon.svg" width="128" alt="Icono de Hypernetics Cleaner">

# Hypernetics Cleaner

**Descubre qué ocupa tu Mac y libera espacio sabiendo qué borras.**

[![Última versión](https://img.shields.io/github/v/release/corezip/hypernetics-cleaner?label=versi%C3%B3n&color=ffc800)](https://github.com/corezip/hypernetics-cleaner/releases/latest)
![macOS 13 o posterior](https://img.shields.io/badge/macOS-13%2B-222126?logo=apple&logoColor=white)
![Apple Silicon e Intel](https://img.shields.io/badge/Apple%20Silicon%20e%20Intel-universal-222126)
[![Hecho en Rust](https://img.shields.io/badge/hecho%20en-Rust-222126?logo=rust&logoColor=white)](https://www.rust-lang.org)

[**Descargar**](https://github.com/corezip/hypernetics-cleaner/releases/latest) ·
[Funciones](#funciones) ·
[Instalación](#instalación) ·
[Privacidad](#seguridad-y-privacidad) ·
[Desarrollo](#desarrollo)

<br>

<img src="docs/images/inicio.png" width="860" alt="Pantalla de inicio con el espacio libre y las principales oportunidades de limpieza">

</div>

## Funciones

### Explorar: mira en qué se va el espacio

Recorre el disco en un mapa por tamaños, consulta cuánto ocupa cada tipo de archivo y encuentra los más grandes.

<p align="center"><img src="docs/images/explorar.png" width="760" alt="Mapa de la carpeta personal, con cada carpeta dibujada según su tamaño"></p>

### Limpiar: cada elemento, con su explicación

Encuentra cachés, compilaciones, instaladores, archivos grandes olvidados y duplicados. Cada grupo explica qué es y qué pasa si lo quitas, con una etiqueta de riesgo:

| Etiqueta | Qué significa |
| --- | --- |
| **Seguro** | Se puede volver a crear o descargar. Viene marcado. |
| **Revisar** | Conviene que lo mires antes. Lo marcas tú. |
| **Permanente** | Se borra sin pasar por la Papelera, como las imágenes de Docker. Lo marcas tú. |
| **Informativo** | Solo se muestra. La app no lo borra. |

<p align="center"><img src="docs/images/limpiar.png" width="760" alt="Lista de limpieza con el tamaño, la explicación y el riesgo de cada grupo"></p>

### Apps: quita las que ya no usas

Detecta las que llevan más de 90 días sin abrirse y localiza los datos que dejan en la Biblioteca, para quitarlo todo junto.

<p align="center"><img src="docs/images/apps.png" width="760" alt="Apps sin usar, con los días desde el último uso y su tamaño"></p>

### Claude: una segunda opinión (opcional)

Pide recomendaciones con tu propia suscripción de Claude. Antes de enviar nada ves la lista completa y quitas lo que no quieras compartir. Necesita [Claude Code](https://claude.com/claude-code) instalado y con la sesión iniciada.

<p align="center"><img src="docs/images/claude.png" width="760" alt="Lista de elementos que se enviarían a Claude, cada uno con su casilla"></p>

<p align="center"><sub>Las imágenes usan datos de demostración.</sub></p>

## Instalación

1. Descarga el `.dmg` de la [última versión](https://github.com/corezip/hypernetics-cleaner/releases/latest).
2. Ábrelo y arrastra **Hypernetics Cleaner** a **Applications**.
3. Abre la app. macOS la bloqueará la primera vez.
4. Ve a **Ajustes del Sistema → Privacidad y seguridad**, baja hasta el aviso de Hypernetics Cleaner y pulsa **Abrir igualmente**.

> [!NOTE]
> El bloqueo aparece porque la app no está certificada por Apple. Solo hay que autorizarla una vez por versión.

> [!TIP]
> Para un análisis completo, activa la app en **Privacidad y seguridad → Acceso total al disco**. Sin ese permiso también funciona, pero ve menos carpetas.

## Seguridad y privacidad

- **Tú confirmas.** Nada se borra sin pasar por una pantalla de revisión.
- **Primero, a la Papelera.** Allí van los archivos y apps que eliges, por si quieres recuperarlos. El espacio se libera al vaciarla. La app avisa cuando algo se borra de forma permanente, como las imágenes de Docker o vaciar la Papelera.
- **Tus datos se quedan en tu Mac.** Solo si pides recomendaciones a Claude se envían nombres, rutas, tamaños y fechas. Nunca se envía el contenido de los archivos.

## Desarrollo

Necesitas macOS y una versión reciente de [Rust](https://rustup.rs). La interfaz usa [Dioxus](https://dioxuslabs.com).

```bash
cargo run -p cleaner-app        # abrir la app en modo desarrollo
cargo test -p cleaner-core      # ejecutar las pruebas
```

Para generar la app universal y su instalador en `dist/`:

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
scripts/bundle.sh
```

| Carpeta | Contenido |
| --- | --- |
| [`crates/core`](crates/core) | Análisis, reglas de limpieza y comprobaciones de seguridad |
| [`crates/app`](crates/app) | Interfaz de escritorio |
| [`scripts`](scripts) | Generación de la app y del `.dmg` |
| [`docs`](docs) | Diseño, planes e imágenes |

---

<p align="center">Hecho por <a href="https://hypernetics.com.mx">Hypernetics</a></p>
