<p align="center"><img src="crates/app/assets/icon.svg" width="160" alt="Hypernetics Cleaner"></p>

# Hypernetics Cleaner

App para macOS que muestra qué ocupa tu disco y te ayuda a liberarlo. Hecha en Rust por [Hypernetics](https://hypernetics.com.mx).

## Descargar

**[Descargar la última versión](https://github.com/corezip/hypernetics-cleaner/releases/latest)** (macOS 13 o posterior, Apple Silicon e Intel)

1. Abre el `.dmg` y arrastra **Hypernetics Cleaner** a **Applications**.
2. Ábrela. macOS la bloqueará la primera vez, porque la app no está certificada por Apple.
3. Ve a **Ajustes del Sistema → Privacidad y seguridad**, baja hasta el aviso de Hypernetics Cleaner y pulsa **Abrir igualmente**. Solo hace falta una vez por versión.

Para que el análisis sea completo, activa la app en **Privacidad y seguridad → Acceso total al disco**. Sin ese permiso también funciona, pero ve menos carpetas.

## Qué hace

- **Explorar:** mapa del disco, tipos de archivo y archivos más grandes.
- **Limpiar:** cachés, restos de desarrollo, instaladores, archivos olvidados y duplicados.
- **Apps:** programas sin usar, con los restos que dejan.
- **Claude (opcional):** recomendaciones con tu propia suscripción. Necesita [Claude Code](https://claude.com/claude-code) instalado y con la sesión iniciada.

## Seguridad y privacidad

- Nada se borra sin que lo confirmes en una pantalla de revisión.
- Los archivos y apps que eliges van a la Papelera. La app avisa cuando algo se borra de forma permanente, como las imágenes de Docker o vaciar la Papelera.
- Los datos se quedan en tu Mac. Solo si pides recomendaciones a Claude se envían nombres, rutas, tamaños y fechas, que puedes revisar y quitar antes. Nunca se envía el contenido de los archivos.

## Compilar

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo test -p cleaner-core
scripts/bundle.sh
```

El resultado queda en `dist/`.
