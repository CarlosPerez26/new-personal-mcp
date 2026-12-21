# Contrato Técnico de Etapa 4 — Inventario de Dependencias, Alcanzabilidad e Inteligencia de Supply Chain

Este documento define el contrato técnico de la **Etapa 4** de `new-personal-mcp`, en continuidad con [CAPABILITIES.md](CAPABILITIES.md), [STAGE2B_CONTRACT.md](STAGE2B_CONTRACT.md), [STAGE3_CONTRACT.md](STAGE3_CONTRACT.md) y [IMRYD_PROJECTION_CONTRACT.md](IMRYD_PROJECTION_CONTRACT.md).

**Regla de alcance y compatibilidad:**
* Ninguna regla de Etapa 4 reabre ni invalida los criterios aceptados de Etapas 1, 2, 2B o 3.
* No modifica el esquema histórico `schema_version: 1` de `events.jsonl` ni rompe la reconstrucción determinista de `knowledge.db`.
* **Cero llamadas de red por defecto:** `profile_init`, `panoramic_scan`, `inspect_blocks`, `expand_context` y `twin_sync` deben seguir operando **100% offline y de forma determinista**. Cualquier consulta a bases externas de advisories será estrictamente **opt-in** mediante herramienta o parámetro explícito.
* El orden obligatorio de implementación es **4A (Inventario offline y alcance estructural) → 4B (Inteligencia de vulnerabilidades opt-in)**.

---

## 1. Garantías epistémicas transversales de Supply Chain

Un análisis de dependencias combina hechos estáticos del repositorio con inteligencia de amenazas externa que cambia con el tiempo. Para evitar confundir ausencia de datos o falta de conectividad con seguridad, el motor debe mantener **tres dimensiones independientes**:

| Dimensión | Valores canónicos | Qué responde |
| :--- | :--- | :--- |
| **1. Inventario y fijación** (`lockfile_inventory_status`) | `pinned_in_lockfile` \| `manifest_only_unpinned` \| `no_manifests_detected` \| `unsupported_lockfile_format` | ¿Existen manifiestos/lockfiles legibles con versiones exactas fijadas? |
| **2. Alcanzabilidad estructural** (`usage_reachability_status`) | `direct_import_observed` \| `transitive_or_indirect` \| `no_static_import_observed` | ¿Se observan `imports` o `static_references` hacia el paquete en el grafo AST del código fuente? |
| **3. Estado de advisory** (`advisory_status`) | `VULNERABLE` \| `POTENTIALLY_VULNERABLE` \| `PATCH_AVAILABLE` \| `UNSUPPORTED` \| `NO_KNOWN_MATCHING_ADVISORY_FOUND` \| `INCONCLUSIVE` \| `UNVERIFIED` | ¿Qué reportan las fuentes autoritativas consultadas en `checked_at`? |

### 1.1 Invariantes de rigor probatorio
1. **Ausencia de hallazgos no equivale a seguridad:** `NO_KNOWN_MATCHING_ADVISORY_FOUND` indica únicamente que no se encontraron advisories coincidentes en las fuentes y fecha consultadas (`checked_at`). Nunca debe presentarse como "libre de vulnerabilidades".
2. **Fallos de red o lectura = `INCONCLUSIVE` / `UNVERIFIED`:** Si falta el lockfile, no hay red, una fuente externa responde error o el formato no está soportado, el motor **prohíbe** emitir un resultado limpio y debe devolver `INCONCLUSIVE` o `UNVERIFIED` con el motivo explícito.
3. **No colapsar indicadores de riesgo:** CVSS (severidad técnica), EPSS (probabilidad de explotación) y CISA KEV (explotación conocida en campo) son señales ortogonales y deben conservarse en campos separados.
4. **Independencia temporal respecto al AST:** Un CVE descubierto hoy no invalida por sí mismo los hashes físicos ni la vigencia AST (`knowledge_validity: fresh`) de un bloque cuyo código en disco no cambió. Las evaluaciones de advisories se fechan con `checked_at` y `sources_checked`.

---

## 2. Bloque 4A — Inventario determinista offline (`dependency_inventory`)

El objetivo de 4A es superar la limitación actual de `system_surface` (que solo detecta nombres de manifiestos y dependencias declaradas de forma superficial) extrayendo un **inventario reproducible y offline** desde lockfiles y manifiestos, cruzado con el grafo estático del código fuente.

### 2.1 Ecosistemas y artefactos soportados
Por prioridad, el lockfile fijado prevalece sobre el rango declarado en el manifiesto:

| Ecosistema (`ecosystem`) | Lockfile primario | Manifiesto asociado |
| :--- | :--- | :--- |
| `crates.io` | `Cargo.lock` | `Cargo.toml` |
| `npm` | `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` | `package.json` |
| `PyPI` | `poetry.lock`, `uv.lock`, `requirements.txt` (pineado `==`) | `pyproject.toml` |
| `Go` | `go.sum` | `go.mod` |

### 2.2 Estructura por dependencia extraída
Cada entrada del inventario debe incluir:
* `ecosystem`: identificador normalizado (`crates.io`, `npm`, `PyPI`, `Go`).
* `name`: nombre exacto del paquete.
* `declared_req`: especificación en manifiesto (si es directa) o `null` si es transitiva.
* `locked_version`: versión exacta fijada en el lockfile (o `null` si solo existe manifiesto → `lockfile_inventory_status: "manifest_only_unpinned"`).
* `dependency_kind`: `direct` | `transitive` | `dev` | `build` | `unknown`.
* `source_file`, `line_start`, `line_end`, `file_sha256`: procedencia física auditable en el repositorio.
* `usage_reachability_status` y `usage_sites`: lista de ubicaciones (`file_path`, `line`, `symbol_identity` si existe) donde los `imports` / `static_references` del AST referencian el paquete directo.
  * **Límite explícito:** un paquete `transitive` o cargado dinámicamente puede aparecer como `no_static_import_observed`; esto **no** demuestra que sea código muerto ni inalcanzable en tiempo de ejecución.

### 2.3 Garantías de 4A
* **100% offline y determinista:** orden estable por `(ecosystem, name, locked_version, source_file)`.
* **Sin mutar `events.jsonl`:** funciona como capacidad de inspección/escaneo bajo demanda (y puede reutilizar la caché AST en memoria si consulta referencias del código).

---

## 3. Bloque 4B — Inteligencia de vulnerabilidades opt-in (`dependency_audit`)

El objetivo de 4B es cruzar el inventario exacto de 4A contra fuentes autoritativas de vulnerabilidades **solo cuando el usuario o agente lo solicite explícitamente** (`dependency_audit` o parámetro `check_advisories: true`), manteniendo trazabilidad completa de qué se verificó y qué quedó fuera de alcance.

### 3.1 Fuentes y matriz de cobertura
1. **Fuentes consultadas:**
   * **OSV.dev** (`/v1/querybatch`) como fuente primaria unificada para `crates.io`, `npm`, `PyPI` y `Go` (incluyendo advisories de RustSec, GHSA y CVE).
   * **CISA KEV** para marcar explotación activa conocida (`cisa_kev: bool`).
   * **FIRST EPSS** para señal de probabilidad de explotación (`epss_score`, `epss_percentile`).
2. **Modo offline / bundle local opcional:**
   * Debe admitir un parámetro opcional `advisory_bundle_path` (resuelto mediante `resolve_safe_read_path` o ruta explícita autorizada) con `sha256` y `generated_at` declarados para entornos sin salida a internet (p. ej. contenedores `--rm` aislados).
3. **Manejo estricto de errores y aislamiento:**
   * Si no hay conectividad, la fuente retorna error HTTP/timeout o no se proporcionó `advisory_bundle_path`: el reporte conserva el inventario completo de 4A, emite estado **`INCONCLUSIVE`** para la capa de advisories y detalla el error en `limitations` / `warnings`.
   * **Nunca** deshabilita validación TLS ni ejecuta scripts de instalación del proyecto analizado (`cargo`, `npm`, `pip`) para resolver dependencias.

### 3.2 Estructura de hallazgo y reporte
Cada hallazgo de 4B debe incluir:
* `package` (`ecosystem`, `name`, `locked_version`, `dependency_kind`, `source_file:L...`).
* `advisory_id` (ej. `RUSTSEC-2026-0459`, `CVE-2026-119375`, `GHSA-...`).
* `advisory_status`: `VULNERABLE` | `PATCH_AVAILABLE` | `UNSUPPORTED` | etc.
* `affected_range` y `patched_versions` (si existen; si no hay versión parcheada verificada, `null` sin inventarla).
* `cvss_vector` / `cvss_score`, `epss_score` / `epss_percentile`, `cisa_kev`.
* `usage_reachability_status` y `usage_sites` heredados de 4A (exposición `confirmed` / `plausible` / `unknown`).
* `checked_at` (RFC3339 UTC) y `advisory_urls`.
* **Matriz de cobertura del reporte:** separa explícitamente capas examinadas (`Cargo.lock`, `package-lock.json`, etc.) de capas no examinadas (`OS packages`, `container base image`, `tree-sitter C grammars` → `INCONCLUSIVE` / `NOT APPLICABLE`).

### 3.3 Registro opcional en el conocimiento canónico
* Por defecto, `dependency_audit` es **de solo lectura** sobre el almacenamiento canónico.
* Si el usuario o agente decide persistir un hallazgo confirmado (por ejemplo, como `failure_mode` o `discrepancy` mediante `spec_record` / `record_claim`), la evidencia debe anclarse al `source_file` y línea del lockfile/manifiesto y conservar `checked_at` e identificador de advisory en la descripción o metadatos, sin alterar el ciclo de vigencia físico de bloques AST no relacionados.

---

## 4. Criterios de aceptación

### Bloque 4A (Inventario offline)
1. Extrae paquetes y versiones exactas de `Cargo.lock`, `package-lock.json`/`pnpm-lock.yaml` y `go.sum`/`go.mod` con **0 llamadas de red**.
2. Distingue `pinned_in_lockfile` de `manifest_only_unpinned` cuando falta el lockfile.
3. Cruza dependencias directas con `usage_sites` del AST (ej. `rusqlite` → `src/storage.rs`) sin afirmar inalcanzabilidad para transitivas.
4. No modifica `events.jsonl` ni rompe ninguna de las pruebas existentes de Etapas 1–3.

### Bloque 4B (Inteligencia de advisories opt-in)
1. Solo consulta red cuando se invoca explícitamente (`dependency_audit` / `check_advisories: true`); en llamadas normales de `profile_init` o `expand_context` realiza **0 peticiones externas**.
2. Ante fallo de red o fuente inalcanzable, devuelve `INCONCLUSIVE` explícito y nunca `NO_KNOWN_MATCHING_ADVISORY_FOUND`.
3. Mantiene separados `cvss`, `epss` y `cisa_kev`.
4. En una prueba reproducible con fixture/bundle offline que simule `libsqlite3-sys 0.30.1` (`CVE-2026-119375`) y `chrono 0.4.46` (`RUSTSEC-2026-0543`), clasifica el primero como `VULNERABLE` / `PATCH_AVAILABLE` con `usage_sites` en `src/storage.rs` y el segundo como `UNSUPPORTED`.
