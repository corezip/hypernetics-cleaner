# Etapa 1: Análisis y limpieza. Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans. Ejecución elegida: nativa, en esta sesión.

**Goal:** una `.app` de macOS que analiza el disco, lo muestra y limpia con seguridad.

**Architecture:** workspace con `cleaner-core` (sin interfaz) y `cleaner-app` (Dioxus desktop). Todo borrado pasa por `core::clean`, que llama a `core::guard`. El análisis corre en hilos propios y la interfaz consulta contadores atómicos.

**Tech Stack:** Rust 1.94, Dioxus 0.7 estable, rayon, serde, objc2 (Papelera y apps abiertas).

**Spec:** `docs/superpowers/specs/2026-12-29-cleaner-mac-design.md`

## Global Constraints

- Textos en español. Ventana 1180x760, mínimo 960x640. Colores #5B5660 a #222126, acento #FFC800.
- Las pruebas usan solo carpetas temporales y una Papelera falsa; nunca datos reales.
- Tamaño = bloques asignados (`st_blocks * 512`). Sin seguir enlaces ni cambiar de volumen.
- Máximo 150 bloques por carpeta en el mapa.
- Sin `sudo`. Volúmenes de Docker y su disco: intocables.
- Sin `dx`: el CSS va incrustado y un script genera el `.app` con firma local.
- Sin commits: la carpeta no es un repositorio git y el usuario no lo ha pedido.

## Review Focus

- Carpeta de iCloud no descargada: no se descarga al analizar (Task 1).
- Selección de una carpeta y algo dentro de ella: se borra y cuenta una vez (Task 4).
- Ruta sustituida por otra con el mismo nombre tras la revisión: se omite (Task 4).
- Repositorio git escondido varios niveles abajo: la carpeta queda bloqueada (Task 2).
- Docker apagado o con error: aviso, sin bloquear la pantalla (Task 3).

## Tasks

### Task 1: Análisis (`crates/core/src/{scan,kind,treemap,disk}.rs`)

Produces:
- `scan::scan(roots: &[PathBuf], &Progress) -> Option<Scan>` (`None` si se cancela)
- `Scan { roots: Vec<Node>, kinds: BTreeMap<Kind, Total>, large: Vec<FileInfo>, denied: u64, files: u64, at: u64 }`
- `Node { name, size, files, is_dir, children }`; carpetas y archivos de menos de 1 MB se agregan al padre
- `treemap::layout(&[u64], w, h) -> Vec<Rect>`; `disk::space(&Path) -> Space { total, free }`

- [x] Pruebas: total igual a `du` (±1 %); enlace duro contado una vez; enlace simbólico no seguido; archivo disperso por bloques; cancelación; carpeta sin permiso contada; áreas del mapa proporcionales y dentro del marco
- [x] Implementar y pasar `cargo test -p cleaner-core`

### Task 2: Protecciones (`guard.rs`)

Produces: `Policy::new(home, icloud_synced)`, `Policy::check(&Path, &Origin) -> Result<Identity, Deny>`, `Origin::{Rule(RuleId), Manual}`, `Identity { dev, ino }`

- [x] Pruebas de rechazo: `..`, enlace simbólico propio y en un padre, raíces, `~/Library`, carpetas ocultas, `.ssh`, fototeca, `.git`, repositorio anidado, archivo dentro de repositorio, Documentos con iCloud activo, ruta fuera de la regla
- [x] Pruebas de aceptación: archivo en Descargas, `node_modules` junto a `package.json`, `target` junto a `Cargo.toml`, hijo de DerivedData por su regla
- [x] Implementar y pasar

### Task 3: Catálogo (`rules.rs`, `system.rs`)

Produces: `rules::find(&Policy, &Scan) -> Vec<Finding>`; `Finding { id, title, why, risk, items, note }`; `Risk::{Safe, Review, Permanent, Info}`; `Item { label, size, target }`; `Target::{Path, Action, None}`

- [x] Pruebas: solo los seguros vienen marcados; las cachés con regla propia no se repiten en "otras cachés"; las `com.apple.*` se excluyen; Docker con error produce nota; la salida JSON de `simctl` se interpreta; cada elemento propuesto supera `Policy::check`
- [x] Implementar y pasar

### Task 4: Borrado (`clean.rs`)

Produces: `clean::prepare(&Policy, Vec<Item>) -> Vec<Prepared>`, `clean::run(&Policy, &[Prepared], &dyn Trash, history) -> Report { done, skipped, failed }`

- [x] Pruebas: mueve a la Papelera; omite si cambió la identidad; anidados una sola vez; un fallo no detiene el resto; el historial registra fecha, ruta, tamaño y método
- [x] Implementar y pasar

### Task 5: Interfaz (`crates/app`)

Inicio, Explorar (Mapa, Tipos, Archivos grandes), Limpiar, Revisión e Historial. Apps y Claude aparecen desactivados como "pronto".

- [x] Compilar, abrir y comprobar con capturas; interfaz fluida durante el análisis
- [x] Ningún borrado sin pasar por Revisión; lo permanente exige marcar una casilla adicional

### Task 6: Paquete (`scripts/bundle.sh`)

- [x] Genera `dist/Cleaner Mac.app`, con `Info.plist` y firma local; `codesign --verify` y arranque correctos
- [x] Medir el análisis real (objetivo: menos de 2 minutos)
- [x] Revisión final independiente del código, centrada en el borrado
