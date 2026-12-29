# Etapa 3: Claude. Implementation Plan

**Goal:** recomendaciones de Claude con la suscripción del usuario, sin que Claude pueda leer ni borrar nada.
**Spec:** `docs/superpowers/specs/2026-12-29-cleaner-mac-design.md` (5.5 Claude, pantalla Claude).

## Decisiones

- `advisor.rs` elige hasta 300 elementos (100 del catálogo, 100 archivos o carpetas, 100 apps), escribe el texto, ejecuta el CLI y valida la respuesta. No borra ni selecciona.
- Antes de cada consulta se comprueba `claude auth status`: solo se pregunta con sesión de claude.ai, nunca con clave de API.
- Se quitan del entorno todas las variables `ANTHROPIC_*` y `CLAUDE*`, salvo `CLAUDE_CONFIG_DIR`.
- Claude devuelve solo lo que merece una decisión, para no pasar de 3 minutos.
- Añadir un consejo usa las mismas vías que Limpiar, Apps y Explorar, con sus comprobaciones.

## Tasks

- [x] `system.rs`: ejecución con entrada, límite y cancelación
- [x] `advisor.rs`. Pruebas: respuesta válida, inválida, identificador inventado, tiempo agotado, cancelado, sin sesión, clave de API, nombres con órdenes, exclusión de repositorios
- [x] Pantalla Claude; comprobación con capturas y una consulta real
- [x] Revisión independiente, correcciones y paquete final
