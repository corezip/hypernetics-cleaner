# Etapa 2: Apps y duplicados. Implementation Plan

**Goal:** desinstalar apps sin usar con sus restos y eliminar duplicados sin perder nunca la última copia.
**Spec:** `docs/superpowers/specs/2026-12-29-cleaner-mac-design.md` (5.2 Duplicados, 5.4 Apps). Mismas restricciones que la etapa 1.

## Decisiones

- `Origin::App`: `.app` del usuario en `/Applications` o `~/Applications`, como mucho una subcarpeta. Nunca de Apple ni de otro propietario (administrador).
- `Origin::Leftover { app, id, name }`: `guard` recalcula la coincidencia. Solo se mueve si la app ya no está instalada en ese momento.
- `Origin::Duplicate { keep }`: justo antes de mover se compara byte a byte con la copia que se conserva. Si esa copia también está elegida, se rechaza.
- Duplicados desde 1 MB. Los clones APFS se detectan y no cuentan como espacio recuperable. Leer archivos no cambia su fecha de acceso.

## Tasks

- [x] `apps.rs`: lista, último uso, estado y restos. Pruebas: identificador exacto, prefijo de otra app instalada, dos copias de la misma app, coincidencia solo por nombre sin marcar
- [x] `dups.rs`: tamaño, hash parcial y completo. Pruebas: distinto final, enlaces duros, clones, repositorios, paquetes, carpetas ocultas
- [x] `guard.rs` y `clean.rs`: nuevos orígenes. Pruebas: app de Apple, resto con la app instalada, app que falla y conserva sus datos, copia conservada modificada o borrada
- [x] Pantalla Apps y pestaña Duplicados; comprobación con capturas
- [x] Revisión independiente, correcciones y paquete final
