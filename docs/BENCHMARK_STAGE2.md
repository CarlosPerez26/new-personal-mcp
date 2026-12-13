# Comparativa Etapa 2 — Tree-sitter (`AstAdapter`) vs. Línea Base (`block_extractor_v1`)

Este reporte compara los resultados exactos obtenidos sobre los mismos tres commits fijados en [docs/BENCHMARK_BASELINE.md](BENCHMARK_BASELINE.md) tras implementar los adaptadores `treesitter_ts_v1`, `treesitter_rust_v1` y `treesitter_go_v1` ([src/ast.rs](../src/ast.rs)) bajo [docs/STAGE2_CONTRACT.md](STAGE2_CONTRACT.md).

---

## 1. Comparativa global

| Repositorio (Commit) | Métrica | `block_extractor_v1` (Etapa 1) | `AstAdapter` Tree-sitter (Etapa 2) | Variación / Mejora |
| :--- | :--- | :---: | :---: | :--- |
| **`OpenGeometry`** (`7beed5c`) | Archivos / Errores de lote | 1,128 / `[]` (`2.23 s`) | 1,128 / `[]` (`4.69 s`) | Sin errores |
| | Bloques totales | 4,595 | **7,293** | **+58.7%** |
| | `method` | 76 | **815** | **+972%** |
| | `test_case` | 24 | **298** | **+1,141%** |
| | `impl` / `trait` / `class` | 2 / 0 / 0 | **173 / 4 / 16** | Cobertura estructural real |
| | `static_references` | 0 | **44,386** (`5,439` `resolved_static`) | Nuevo grafo estático |
| **`cadcraft`** (`8273ef2`) | Archivos / Errores de lote | 100 *(abortó pág. 2)* / 1 error | **1,456 / `[]`** (`17.33 s`, 15 págs.) | **Cobertura 100% sin abortos** |
| | Bloques totales | 522 *(solo pág. 1)* | **25,455** | Escala completa |
| | `method` (dentro de `impl`) | **0** | **5,262** | **De 0 a 5,262 métodos** |
| | `static_references` | 0 | **210,577** (`26,169` `resolved_static`) | Nuevo grafo estático |
| **`gin`** (`be25bc2`) | Archivos / Errores de lote | 116 / `[]` (`74.7 ms`) | 116 / `[]` (`513.4 ms`) | Sin errores |
| | Bloques totales | 1,107 | **1,541** | **+39.2%** |
| | `method` (*receivers* Go) | **0** | **430** | **De 0 a 430 métodos** |
| | `test_case` | 0 | **669** | Tests separados de `function` |
| | `struct` / `interface` / `type_alias` | 0 / 0 / 175 (`type`) | **125 / 20 / 35** | Tipos diferenciados |
| | `static_references` | 0 | **6,927** (`750` `resolved_static`) | Nuevo grafo estático |

---

## 2. Taxonomía de `unresolved` observada

En lugar de mezclar errores o silenciar zonas ciegas, los adaptadores clasificaron explícitamente cada elemento no resuelto:

* **`OpenGeometry`:** `3,844` `external_context_required` (invocaciones de macros Rust), `332` `unsupported_construct` (archivos `.json`/`.mdx`/`.m`/`.mm` en fallback), `1` `syntax_error`.
* **`cadcraft`:** `23,168` `external_context_required` (macros Rust), `130` `unsupported_construct`, `35` `syntax_error`, `3` `parser_unparsed` (archivos binarios omitidos vía `binary_skip_v1` sin abortar el lote).
* **`gin`:** `17` `unsupported_construct` (archivos no-Go en fallback), `4` `syntax_error`.

---

## 3. Conclusión técnica

1. **Los 4 problemas de la línea base quedaron resueltos y medidos:** recuperación de `5,262` métodos `impl` en Rust (`cadcraft`), `430` métodos con *receiver* en Go (`gin`), `0` abortos de lote ante archivos binarios no-UTF8 y soporte completo para `external_dir` personalizado.
2. **Grafo navegable listo:** junto con `expand_context` ([src/engine.rs](../src/engine.rs)), las referencias estáticas extraídas (`static_reference` con `detected` / `resolved_static`) y las relaciones almacenadas en SQLite ya permiten navegación acotada por vecindad con detección de ciclos y desambiguación explícita.

---

## 4. Consolidación de Etapa 2: Coste normalizado y resolución sin ambigüedad

Tras aplicar la fase de consolidación (resolución estática estricta sin falsos positivos en homónimos, puente `target_identity` en `expand_context`, validación de límites/vigencia y pruebas E2E en `stdio`, `HTTP` y `CLI`), se midió el coste normalizado por unidad y referencia extraída:

| Repositorio | Bloques | Referencias (`resolved_static`) | Tiempo total | `ms / bloque` | `ms / (bloque + ref)` |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **`OpenGeometry`** (`7beed5c`) | 7,293 | 44,386 (`5,416`, `-23` homónimos) | `3,427.1 ms` | `0.470 ms` | **`0.066 ms`** |
| **`cadcraft`** (`8273ef2`) | 25,455 | 210,577 (`25,132`, `-1,037` homónimos) | `17,104.0 ms` | `0.672 ms` | **`0.072 ms`** |
| **`gin`** (`be25bc2`) | 1,541 | 6,927 (`738`, `-12` homónimos) | `510.0 ms` | `0.331 ms` | **`0.060 ms`** |

* La reducción de `resolved_static` (`-23` en `OpenGeometry`, `-1,037` en `cadcraft`, `-12` en `gin`) corresponde exactamente a llamadas a nombres homónimos que ahora se conservan en estado `detected` en lugar de resolverse de forma ambigua.
* El coste normalizado se mantiene consistente entre **`0.060 ms` y `0.072 ms`** por unidad o referencia extraída en los tres ecosistemas.

---

## 5. Cierre reproducible de Etapa 2 (`scripts/benchmark_stage2.py`)

Para cumplir de forma reproducible los criterios de aceptación de [docs/STAGE2_CONTRACT.md](STAGE2_CONTRACT.md), [scripts/benchmark_stage2.py](../scripts/benchmark_stage2.py) exige un árbol Git limpio (`git status --porcelain` vacío, salvo `--allow-dirty`), recompila el binario `--release`, registra el compilador y el hash de dependencias, sitúa cada repositorio exactamente en su SHA de 40 caracteres (verificando `git rev-parse HEAD` tanto en clones nuevos como existentes), limpia los directorios temporales y exige que `expand_context` devuelva un grafo no trivial (`nodes >= 2`, `relations >= 1`, `ast_files_scanned <= 100`):

* **Commit evaluado (`mcp_commit`):** `0e3c8bae589bd1b974a5fec0a4e46f9da1c26a73` (`mcp_dirty: false`)
* **Compilador (`rustc`):** `rustc 1.100.0 (0ef1bc386 2026-11-09)`
* **Dependencias (`Cargo.lock` SHA-256):** `2a02110ad08742cfcff50a0901bade6fb4f8b574b4e788e0d47edbe1affe48b2`

| Repositorio (SHA completo) | Bloques | Refs (`resolved_static`) | `inspect_blocks` | `ms / (bloque + ref)` | `expand_context` (`max_scan_files=100`) |
| :--- | :---: | :---: | :---: | :---: | :--- |
| **`OpenGeometry`** (`7beed5c540133a88ecd49c6229f9640a361df77a`) | 7,293 | 44,418 (`5,531`) | `3,353.7 ms` | `0.065 ms` | `ok: true` (`680.1 ms`, `100` AST, **`25` nodos, `27` rels**) |
| **`cadcraft`** (`8273ef22d6170d81c2aeec8bcf5d53d9f8c02ff0`) | 25,455 | 210,577 (`26,000`) | `16,442.1 ms` | `0.070 ms` | `ok: true` (`3,249.8 ms`, `100` AST, **`13` nodos, `12` rels**) |
| **`gin`** (`be25bc22a6b1ac7a4567a049627923f00004909d`) | 1,541 | 7,026 (`774`) | `522.6 ms` | `0.061 ms` | `ok: true` (`1,208.5 ms`, `99` AST, **`25` nodos, `24` rels**) |

* **Reproducción:** `python3 scripts/benchmark_stage2.py` (falla si el workspace tiene cambios sin commit, si algún SHA difiere o si `expand_context` devuelve un grafo trivial).




