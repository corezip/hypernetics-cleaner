# Cleaner Mac: diseño

Fecha: 2026-12-29. Estado: aprobado por el usuario el 2026-12-29.
Marcas: **[U]** lo decidió el usuario. **[P]** propuesta nuestra, corregible.

## 1. Intención

El usuario tiene la MacBook (M3 Pro, 18 GB de RAM, disco de 460 GB) casi llena: 35 GB libres. Quiere ver qué ocupa el espacio y recuperarlo sin miedo a romper nada, como hacían los limpiadores que usaba en Windows. [U]

Uso exclusivamente personal, en esta Mac. [U]

## 2. Objetivos

1. Mostrar qué tipos de archivo, carpetas y archivos consumen más. [U]
2. Limpiar archivos innecesarios. [U]
3. Detectar y desinstalar programas sin usar, con sus restos. [U]
4. Obtener recomendaciones de Claude con la suscripción del usuario. [U]
5. Estética de la imagen de referencia. [U]

### Fuera de alcance [P]

Distribución, cuentas, actualizaciones automáticas, antivirus, "optimizar RAM", limpieza programada en segundo plano, otros discos, Windows/Linux, borrado de archivos del sistema o que requieran `sudo`.

### Lo que la haría un fracaso [P]

- Borrar algo que el usuario quería conservar.
- Que algo se borre sin una confirmación explícita.
- Mostrar cifras de espacio engañosas.
- Que Claude pueda ejecutar o borrar algo.

## 3. Enfoques considerados

- **A. Dioxus desktop (elegido por el usuario).** Todo en Rust con CSS; lógica nativa llamada directamente. Contra: menos componentes hechos.
- **B. Tauri.** Mismo resultado visual y más ejemplos, pero dos partes que comunicar.
- **C. egui.** Rust puro y rápido, pero sin CSS: más trabajo para un resultado menos fiel.

## 4. Pantallas

Idioma: español. [P] Ventana de 1180x760, redimensionable, mínimo 960x640. [P]

```
+--------------------------------------------------------------+
| (o) Cleaner.      Inicio  Explorar  Limpiar  Apps  Claude    |
|                                                              |
|  . . . .   Libera.                          . . . . . . .    |
|  . . . .   35 GB libres de 460 GB           . . . . . . .    |
|  . . . .   ( Explorar )  [ Analizar ]                        |
|                                                              |
|   Desarrollo   17 GB   Cachés   21 GB   Apps sin uso  6 GB   |
|   Xcode, uv, npm       Navegadores...   Navicat, ...         |
|   ( Ver ) [ Limpiar ]  ( Ver ) [Limpiar]  ( Ver ) [ Quitar ] |
|                        o . . .                               |
+--------------------------------------------------------------+
```

- **Referencia:** `referencia-ui.png`, junto a este documento. Se busca el mismo estilo, no una copia exacta; el usuario lo valida con capturas al final de la etapa 1. [P]
- **Estilo:** fondo degradado de #5B5660 a #222126, acento #FFC800 con brillo en el botón principal, botones tipo píldora, tramas de puntos, título grande con punto final. Fuente del sistema. Los hexágonos amarillos y el fondo claro de la imagen son el marco de la maqueta y no se reproducen. [P]
- **Inicio:** espacio libre, botón Analizar, progreso y tarjetas con lo más recuperable.
- **Explorar:** tres vistas, `Mapa` (treemap navegable), `Tipos` y `Archivos grandes`. Cada elemento permite mostrar en Finder o añadir a la selección. El mapa dibuja como máximo 150 bloques por carpeta y agrupa el resto como "Otros".
- **Limpiar:** categorías con tamaño, explicación, nivel de riesgo y contenido desplegable. Incluye duplicados.
- **Apps:** nombre, tamaño, último uso y restos asociados.
- **Claude:** estado de la conexión, vista previa de lo que se enviará, botón para pedir el análisis y lista de recomendaciones.
- **Revisión:** todo borrado pasa por una pantalla final con la lista exacta, el total y si es recuperable.

## 5. Comportamiento

### 5.1 Análisis

- Recorre la carpeta personal, `/Applications`, `/Library` y `/opt/homebrew`, en paralelo y en solo lectura. No sigue enlaces simbólicos ni cruza a otros volúmenes.
- Mide el espacio realmente asignado (bloques), no el tamaño aparente: importa en archivos dispersos como el disco de Docker. Los enlaces duros se cuentan una vez.
- Los clones APFS comparten bloques, así que la suma puede exceder lo que se recupera. La interfaz dice "hasta X GB" y tras limpiar muestra el cambio real de espacio libre.
- Muestra progreso, se puede cancelar y cuenta las rutas sin permiso.
- La diferencia entre lo usado en el volumen y lo encontrado aparece como "Sistema y no analizado".
- La app no tiene hoy Acceso total al disco. Funciona sin él y explica cómo concederlo; nunca lo exige.
- El último resumen se guarda para abrir rápido, con su fecha. Antes de borrar siempre se vuelve a comprobar cada ruta.
- Tipos: vídeo, imágenes, audio, documentos, comprimidos e instaladores, código, apps, discos y máquinas virtuales, cachés, otros.

### 5.2 Limpieza

Catálogo fijo de reglas dentro del código. La app nunca sugiere por sí misma nada que no esté en él; Claude sí puede hacerlo (5.5).

| Riesgo | Qué incluye | Selección inicial |
|---|---|---|
| Seguro | DerivedData; cachés de npm, pnpm, Yarn, uv, Homebrew, Go, SwiftPM y Gradle; registros antiguos | Marcado |
| Revisar | Compilaciones de proyectos (`node_modules`, `target`; añadido el 2026-12-29), cachés de otras apps, modelos de Hugging Face, navegadores de Playwright, archivos de Xcode, instaladores en Descargas, archivos de más de 500 MB sin abrir en 6 meses, duplicados | Sin marcar |
| Permanente | Docker, versiones de iOS para simuladores, vaciar la Papelera | Sin marcar, con aviso |

- **Papelera por defecto.** Mover a la Papelera no libera espacio hasta vaciarla: la app lo dice y ofrece vaciarla como paso separado. Vaciarla elimina todo su contenido, también lo que ya estaba, y el aviso lo indica.
- **Docker y simuladores** usan sus propios comandos (`docker`, `xcrun simctl`), que borran de forma permanente. En Docker solo se ofrecen caché de compilación e imágenes sin usar; nunca volúmenes, que pueden contener bases de datos. Si Docker no responde, se indica y se omite. Nunca se borra su disco directamente.
- **Máquinas virtuales de Claude Desktop** (12 GB): solo se informan, sin botón de borrar, hasta verificar que se regeneran sin perder datos.
- **App abierta:** si la dueña de una caché está en ejecución, se pide cerrarla o se omite.
- **Duplicados:** mismo tamaño, después hash parcial y después hash completo. Solo en Descargas, Documentos, Escritorio, Películas, Imágenes y Música, sin entrar en fototecas, paquetes ni repositorios git. Siempre se conserva al menos una copia.

### 5.3 Protecciones

- Bloqueadas siempre: rutas del sistema, raíces de carpetas personales, Llaveros, `.ssh`, `.gnupg`, Mail, Mensajes, fototecas, iCloud Drive, carpetas `.git` y la propia app.
- Cada ruta se resuelve y valida justo antes de borrar: si cambió, es un enlace simbólico o sale de la zona permitida, se omite.
- Un fallo no detiene el resto. Al final se listan éxitos, omisiones y errores.
- Historial local de cada limpieza: fecha, ruta, tamaño y método.

**Zona permitida.** Es una lista cerrada; todo lo demás se ve en Explorar pero no se puede seleccionar, y se explica por qué. [P]

| Origen | Qué se puede borrar |
|---|---|
| Regla del catálogo | Solo las rutas exactas de esa regla |
| Selección manual en Explorar, o consejo de Claude | Elementos dentro de Descargas, Documentos, Escritorio, Películas, Imágenes y Música, y otras carpetas visibles de la carpeta personal; nunca esas raíces |
| Apps | La app y los restos identificados en `~/Library` |

- Fuera del catálogo y de Apps, `~/Library`, las carpetas ocultas, `/Library` y `/opt/homebrew` son solo informativos. También el disco de Docker y las máquinas virtuales de Claude Desktop.
- Una carpeta que contenga un repositorio git o cualquier elemento bloqueado no se puede borrar entera. Dentro de un proyecto sí se pueden seleccionar carpetas regenerables reconocidas: `node_modules` junto a `package.json` y `target` junto a `Cargo.toml`.
- **iCloud:** hoy Escritorio y Documentos no se sincronizan (comprobado el 2026-12-29). La app lo comprueba en cada análisis; si se activa, ambas quedan bloqueadas, porque borrar ahí borraría en los demás dispositivos.

### 5.4 Apps

- Lee `/Applications` y `~/Applications`. "Sin usar" significa más de 90 días según el último uso que registra macOS. Si no hay fecha (caso real: calibre) se muestra "Sin datos", nunca "sin usar".
- Los restos se buscan por identificador de la app en las carpetas de `~/Library`. Las coincidencias solo por nombre se muestran sin marcar.
- App y restos van a la Papelera. Las apps de Apple no se pueden desinstalar. Las que necesitan permisos de administrador o su propio desinstalador se señalan y se abren en Finder.

### 5.5 Claude

- Ejecuta el `claude` ya instalado, sin modificarlo, con la sesión del usuario. La app nunca lee, pide ni guarda credenciales. Si no hay sesión, indica que se inicie desde Claude Code.
- Invocación en modo `-p`, con salida JSON validada por esquema, `--safe-mode`, `--strict-mcp-config`, `--no-session-persistence` y `--tools ""`: Claude no puede leer archivos ni ejecutar nada. Se lanza desde una carpeta vacía y sin `ANTHROPIC_API_KEY` ni `ANTHROPIC_AUTH_TOKEN` en el entorno, para usar la suscripción. No se usa `--bare`.
- Analiza también archivos fuera del catálogo, que es donde más aporta. Se eligen los de mayor tamaño: hasta 100 resultados del catálogo, 100 archivos o carpetas de la zona permitida y 100 apps. [P]
- Se envían como máximo esos 300 elementos: identificador, ruta con `~` en lugar de la carpeta personal, tamaño, fechas, tipo y categoría. Nunca contenido. El usuario ve el texto exacto y puede excluir elementos antes de enviar.
- Los nombres de archivo se tratan como datos no confiables. Claude responde con identificadores, no con rutas: los desconocidos se descartan.
- Cada recomendación tiene veredicto (eliminar, revisar, conservar), motivo y confianza. Añadirla a la selección es manual, y sigue sujeta a las protecciones y a la pantalla de revisión.
- Solo se llama a Claude cuando el usuario pulsa el botón. Límite de 3 minutos, cancelable. Sin Claude, el resto de la app funciona igual.
- La documentación de Anthropic apunta a que este uso personal es válido, pero no lo confirma expresamente. La integración queda aislada para poder cambiarla.

## 6. Estructura

Workspace de Cargo: [P]

- `core`: análisis, clasificación, reglas, duplicados, apps, protecciones y borrado. Sin interfaz.
- `advisor`: resumen para Claude, ejecución y validación de la respuesta.
- `app`: interfaz Dioxus y estado.

Todo borrado pasa por un único módulo de `core`, que aplica las protecciones. El análisis corre fuera del hilo de la interfaz.

## 7. Etapas

1. **Análisis y limpieza:** Inicio, Explorar, Limpiar (sin duplicados), Revisión, historial y `.app` utilizable.
2. **Apps y duplicados.**
3. **Claude.**

Cada etapa termina con una app que se puede usar.

## 8. Pruebas

- Unitarias y de integración de `core` sobre carpetas temporales; nunca sobre datos reales.
- Protecciones primero: enlaces simbólicos, rutas con `..`, rutas que cambian entre revisión y borrado, enlaces duros, archivos dispersos.
- `advisor` con un ejecutable `claude` falso: respuesta válida, inválida, identificador inventado, tiempo agotado y sesión ausente.
- Comparación de totales con `du` en una carpeta conocida: diferencia máxima del 1 %.
- Objetivo: análisis de la carpeta personal (unos 8 millones de entradas en el volumen) en menos de 2 minutos, con la interfaz fluida.

## 9. A criterio de quien construye

Librerías concretas, algoritmo del mapa, formato de guardado, animaciones, icono y textos menores.
