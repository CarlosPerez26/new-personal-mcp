# Línea Base Externa — `block_extractor_v1` (Pre-Tree-sitter)

Este documento registra la línea base reproducible de `new-personal-mcp` (Etapa 1 congelada en `16c003a` / `20c30e1`) sobre tres repositorios open-source reales en **TypeScript/JS**, **Rust** y **Go**, ejecutados en modo `storage_mode: "external"` antes de introducir adaptadores **Tree-sitter** en la Etapa 2.

---

## 1. Repositorios y commits fijados

| Ecosistema | Repositorio | Commit (`HEAD`) | Tamaño / Archivos en `panoramic_scan` |
| :--- | :--- | :--- | :--- |
| **TypeScript / JS + Rust** | `OpenGeometry-io/OpenGeometry` | `7beed5c540133a88ecd49c6229f9640a361df77a` (`7beed5c`) | 1,157 archivos (`185.9 ms`) |
| **Rust** | `storytold/cadcraft` | `8273ef22d6170d81c2aeec8bcf5d53d9f8c02ff0` (`8273ef2`) | 1,540 archivos (`259.0 ms`) |
| **Go** | `gin-gonic/gin` | `be25bc22a6b1ac7a4567a049627923f00004909d` (`be25bc2`) | 116 archivos (`55.7 ms` en scan) |

---

## 2. Resultados de `inspect_blocks` (`block_extractor_v1`, `max_files=100`)

| Repositorio | Archivos inspeccionados / candidatos | Páginas | Tiempo total | Errores de lote | Bloques totales | Desglose por `kind` |
| :--- | :---: | :---: | :---: | :--- | :---: | :--- |
| **`OpenGeometry`** | 1,128 / 1,128 | 12 | `2228.0 ms` | Ninguno (`[]`) | **4,595** | `function`: 3,855 · `module`: 390 · `struct`: 304 · `type`: 174 · `method`: 76 · `module_bootstrap`: 71 · `enum`: 49 · `function_or_handler`: 44 · `test_case`: 24 · `impl`: 2 · `interface`: 1 |
| **`cadcraft`** | 100 / 1,480 *(abortó en pág. 2)* | 2 | `497.0 ms` | `packaging/macos/dmg/background.tiff`: non-UTF8 | **522** *(pág. 1)* | `function`: 364 · `struct`: 88 · `module`: 28 · `impl`: 22 · `enum`: 12 · `module_bootstrap`: 8 · **`method`: 0** |
| **`gin`** | 116 / 116 | 2 | `74.7 ms` | Ninguno (`[]`) | **1,107** | `function`: 911 · `type`: 175 · `module`: 17 · `module_bootstrap`: 4 · **`method`: 0** |

---

## 3. Casos de control verificados y fallos concretos de `block_extractor_v1`

El análisis de muestras reales confirma exactamente por qué se requieren adaptadores sintácticos (`tree-sitter`) y tres ajustes operativos en el motor:

1. **Rust — Métodos dentro de `impl` omitidos (`cadcraft` y `OpenGeometry`):**
   * En `vendor/wgpu-hal/src/gles/fence.rs` (198 líneas), `block_extractor_v1` solo extrajo `GLFence` (`struct`), `Fence` (`struct`) y `impl: crate (L30-L30)` como una línea suelta, **omitiendo todos los métodos `fn` dentro del bloque `impl`** porque `detect_ts_or_rust_header` restringe Rust a `depth == 0`.
   * Resultado medible: **`method: 0`** en 72 archivos `.rs` de `cadcraft`.
2. **Go — Métodos con *receiver* omitidos (`gin`):**
   * En `gin.go` (944 líneas), el extractor detectó 16 bloques (`Engine`, `HandlerFunc`, `RouteInfo`, etc.), pero **omitió todos los métodos de receptor** como `func (engine *Engine) Use(...)` porque busca `func <ident>` y falla cuando sigue `(`.
   * Resultado medible: **`method: 0`** en 99 archivos `.go` de `gin`.
3. **TypeScript — Buena base en clases/funciones simples (`OpenGeometry`):**
   * En `main/opengeometry-three/src/marks/og-mark.ts` (46 líneas), delimitó correctamente `OGMark.rollback (L13-L27)`, `OGMark.release (L28-L34)`, `createMark (L37-L42)` y `markStats (L44-L46)`.
   * Quedaron como `module` único 215 `.json` y 44 `.mdx` (además de 17 `.m`/`.mm` Objective-C++).
4. **Fricciones operativas descubiertas en el motor:**
   * **Archivos binarios / no-UTF8 en lotes (`cadcraft`):** `packaging/macos/dmg/background.tiff` abortó toda la página 2 de `inspect_blocks`. En lugar de listar extensiones binarias a mano, `inspect_blocks` en modo lote debe omitir cualquier archivo no-UTF8 reportándolo en `warnings` (`parser_unparsed` / binario omitido) sin abortar el lote.
   * **`external_dir` personalizado en `profile_init`:** al pasar un `external_dir` distinto al directorio por defecto (`$HOME/.personal-mcp/projects/<id>`), `load_profile_for_repo` no lo localiza en llamadas posteriores si no existe un índice o puntero por `repo_path`.
   * **`vendor/` en escaneos:** proyectos con `vendor/` incluido (como `cadcraft`) inflan el volumen de candidatos si no se excluye por defecto o perfil.

---

## 4. Criterio de comparación para Etapa 2 (`tree-sitter`)

Al implementar los adaptadores `treesitter_ts_v1`, `treesitter_rust_v1` y `treesitter_go_v1` bajo [docs/STAGE2_CONTRACT.md](STAGE2_CONTRACT.md), se volverán a ejecutar exactamente sobre estos tres commits (`7beed5c`, `8273ef2`, `be25bc2`) midiendo:
1. Recuperación de **métodos `impl` en Rust** (`cadcraft` y `OpenGeometry`) y **métodos con *receiver* en Go** (`gin`) desde `0` hasta cobertura real.
2. Cero abortos de lote ante archivos binarios no-UTF8 (`cadcraft` completando las 15 páginas de 1,480 candidatos).
3. Extracción de referencias estáticas (`static_reference` con `resolution_status`: `detected` / `resolved_static`) y clasificación explícita de `unresolved`.
