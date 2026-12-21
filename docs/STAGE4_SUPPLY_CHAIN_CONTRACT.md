# Contrato Técnico de Etapa 4 — Inventario de Dependencias, Alcanzabilidad e Inteligencia de Supply Chain

Este documento define el contrato técnico de la **Etapa 4** de `new-personal-mcp`, en continuidad con [CAPABILITIES.md](CAPABILITIES.md), [STAGE2B_CONTRACT.md](STAGE2B_CONTRACT.md), [STAGE3_CONTRACT.md](STAGE3_CONTRACT.md) y [IMRYD_PROJECTION_CONTRACT.md](IMRYD_PROJECTION_CONTRACT.md).

**Regla de alcance y compatibilidad:**
* Ninguna regla de Etapa 4 reabre ni invalida los criterios aceptados de Etapas 1, 2, 2B o 3.
* No modifica el esquema histórico `schema_version: 1` de `events.jsonl` ni rompe la reconstrucción determinista de `knowledge.db`.
* **Cero llamadas de red por defecto:** `profile_init`, `panoramic_scan`, `inspect_blocks`, `expand_context` y `twin_sync` deben seguir operando **100% offline y de forma determinista**. Cualquier consulta a bases externas de advisories será estrictamente **opt-in** mediante herramienta o parámetro explícito.
* El orden obligatorio de implementación es **4A (Inventario offline y alcance estructural) → 4B (Inteligencia de vulnerabilidades opt-in)**.

---

## 1. Garantías epistémicas transversales de Supply Chain

Un análisis de dependencias combina hechos estáticos del repositorio con inteligencia de amenazas externa que cambia con el tiempo. Para evitar confundir ausencia de datos, falta de conectividad o paquetes sin mantenimiento con seguridad, el motor separa el inventario offline (4A) de tres dimensiones independientes de evaluación de advisories (4B):

### 1.1 Dimensiones de inventario y alcanzabilidad (Bloque 4A)

| Dimensión | Valores canónicos | Qué responde |
| :--- | :--- | :--- |
| **1. Inventario y fijación** (`lockfile_inventory_status`) | `pinned_in_lockfile` \| `manifest_only_unpinned` \| `partial_manifest_only` \| `no_manifests_detected` \| `unsupported_lockfile_format` | ¿Existen manifiestos/lockfiles legibles con versiones exactas fijadas? |
| **2. Alcanzabilidad estructural** (`usage_reachability_status`) | `direct_import_observed` \| `transitive_or_indirect` \| `no_static_import_observed` \| `unknown` | ¿Se observan `imports` hacia un paquete directo en AST o únicamente relación transitiva en el grafo de paquetes? |

### 1.2 Dimensiones independientes de estado en 4B

Se prohíbe colapsar afectación, disponibilidad de parche y cobertura de consulta en un solo campo `advisory_status`. Tampoco se permite usar `UNSUPPORTED` para mezclar paquetes sin mantenimiento, formatos no soportados y consultas fallidas. Toda evaluación de 4B debe reportar **tres campos ortogonales**:

| Dimensión | Valores canónicos | Qué responde |
| :--- | :--- | :--- |
| **1. Estado de afectación** (`vulnerability_status`) | `VULNERABLE` \| `POTENTIALLY_VULNERABLE` \| `NO_KNOWN_ADVISORY` \| `UNMAINTAINED` \| `UNKNOWN` | ¿La versión evaluada está afectada por un advisory conocido o carece de mantenimiento? |
| **2. Estado de corrección** (`fix_status`) | `PATCH_AVAILABLE` \| `NO_PATCH_PUBLISHED` \| `UNKNOWN` \| `NOT_APPLICABLE` | ¿Existe una versión corregida verificada en las fuentes consultadas? |
| **3. Estado de consulta** (`query_status`) | `VERIFIED_COMPLETE` \| `PARTIAL_COVERAGE` \| `INCONCLUSIVE` \| `UNVERIFIED` \| `NOT_QUERIED` | ¿Qué cobertura efectiva tuvo la consulta hacia las fuentes autoritativas? |

#### Combinaciones válidas y reglas de coherencia
* Una versión afectada con parche publicado se expresa simultáneamente como `vulnerability_status: "VULNERABLE"` + `fix_status: "PATCH_AVAILABLE"` + `query_status: "VERIFIED_COMPLETE"` (o `"PARTIAL_COVERAGE"` si una fuente secundaria falló).
* Un paquete sin mantenimiento sin CVE adicional se expresa como `vulnerability_status: "UNMAINTAINED"` + `fix_status: "NO_PATCH_PUBLISHED"` (o `"UNKNOWN"`) + `query_status: "VERIFIED_COMPLETE"`.
* Si `vulnerability_status == "NO_KNOWN_ADVISORY"` y `query_status == "VERIFIED_COMPLETE"`, entonces `fix_status == "NOT_APPLICABLE"`.
* Si una consulta falla por red o formato, `query_status` es `"INCONCLUSIVE"` o `"UNVERIFIED"` y `vulnerability_status` debe permanecer `"UNKNOWN"` (para la fuente fallida), **nunca** `"NO_KNOWN_ADVISORY"`.

### 1.3 Invariantes de rigor probatorio
1. **Ausencia de hallazgos no equivale a seguridad:** `NO_KNOWN_ADVISORY` con `VERIFIED_COMPLETE` indica únicamente que no se encontraron advisories coincidentes en las fuentes y fecha consultadas (`checked_at`). Nunca debe presentarse como "libre de vulnerabilidades".
2. **No colapsar indicadores de riesgo:** CVSS (severidad técnica), EPSS (probabilidad de explotación) y CISA KEV (explotación conocida en campo) son señales ortogonales y deben conservarse en campos separados.
3. **Independencia temporal respecto al AST:** Un CVE descubierto hoy no invalida por sí mismo los hashes físicos ni la vigencia AST (`knowledge_validity: fresh`) de un bloque cuyo código en disco no cambió.
4. **Separación entre referencias del código y grafo de paquetes:** Los `usage_sites` solo registran `imports` / `static_references` desde código fuente hacia dependencias directas. Las dependencias transitivas se vinculan mediante aristas del grafo de paquetes (`dependency_edges`: `parent_package -> child_package`), nunca atribuyendo imports directos falsos a archivos fuente del proyecto.

---

## 2. Bloque 4A — Inventario determinista offline (`dependency_inventory`)

El objetivo de 4A es extraer un **inventario reproducible y 100% offline** desde los lockfiles y manifiestos soportados, separando dependencias directas de transitivas y vinculando las directas con sus puntos de uso en el código fuente.

### 2.1 Alcance de formatos por fase

| Fase | Ecosistema (`ecosystem`) | Lockfile / Artefacto | Manifiesto asociado | Regla específica |
| :--- | :--- | :--- | :--- | :--- |
| **Primera implementación (4A v1)** | `crates.io` | `Cargo.lock` | `Cargo.toml` | Recorrer el grafo desde las raíces de `Cargo.toml` (`[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`) para derivar `dependency_kind`; si una transitiva es ambigua o inalcanzable desde las raíces, conservar `unknown`. |
| **Primera implementación (4A v1)** | `npm` | `package-lock.json` | `package.json` | Usar `packages` / `dependencies` fijadas en `package-lock.json`; distinguir `dependencies` vs `devDependencies` desde `package.json`. |
| **Primera implementación (4A v1)** | `Go` | `go.sum` | `go.mod` | **Cruzar `go.sum` con `go.mod`:** no presentar automáticamente todos los módulos históricos o de checksums de `go.sum` como dependencias actualmente resueltas; marcar como resueltas solo las coherentes con `go.mod` (`require` directo/indirecto). |
| **Extensiones posteriores** | `npm` | `pnpm-lock.yaml`, `yarn.lock` | `package.json` | Fuera de 4A v1; si aparecen sin `package-lock.json`, reportar `unsupported_lockfile_format` + datos de manifiesto (`manifest_only_unpinned`). |
| **Extensiones posteriores** | `PyPI` | `poetry.lock`, `uv.lock` | `pyproject.toml` | Fuera de 4A v1; hasta implementarse, reportar `unsupported_lockfile_format`. |
| **Parcial / No completo** | `PyPI` | `requirements.txt` | `pyproject.toml` (opcional) | **Nunca asumir que `requirements.txt` representa un lockfile completo** ni un grafo transitivo completo; si se lee en el futuro, etiquetarlo como `partial_manifest_only`. |

### 2.2 Correspondencia entre paquetes e imports por ecosistema

La vinculación entre un paquete del inventario y los `imports` del AST debe respetar las reglas de normalización de cada ecosistema:

1. **Rust (`crates.io`):**
   * Distinguir el nombre del paquete en `Cargo.toml` (`name`, p. ej. `new-personal-mcp`) del nombre del crate importable en `.rs`.
   * No asumir que reemplazar `-` por `_` es suficiente en todos los casos.
   * Resolver aliases declarados en `Cargo.toml` mediante `package = "..."` (p. ej. `mi_alias = { package = "nombre-real", ... }`) y, cuando el manifiesto o fuente local esté accesible, considerar `[lib] name`.
   * Si no existe evidencia suficiente para mapear paquete → crate importado, marcar `usage_reachability_status: "unknown"` en lugar de forzar una coincidencia nominal.
2. **npm (`npm`):**
   * Normalizar imports de subrutas a la raíz del paquete: `pkg/sub/path` → `pkg`.
   * Manejar correctamente paquetes *scoped*: `@scope/pkg/subpath` → `@scope/pkg` (conservando el scope + nombre del paquete y sin confundir subrutas con paquetes independientes).
3. **Go (`Go`):**
   * Resolver imports comparando la ruta del módulo declarada en `go.mod` (`module ...` y `require ...`) con los prefijos de las rutas de importación observadas en archivos `.go`.
   * Conservar explícitamente las limitaciones cuando un módulo contiene múltiples subpaquetes o reemplazos locales (`replace`).
4. **PyPI (`PyPI`, cuando se habilite en extensiones posteriores):**
   * Declarar explícitamente que la correspondencia entre nombre de distribución y módulo importable es **best-effort**.
   * Prohibido asumir equivalencias como `scikit-learn` ≡ `sklearn`, `Pillow` ≡ `PIL` o `PyYAML` ≡ `yaml` sin evidencia de un mapeo explícito.
   * Si no existe un mapeo fiable, utilizar `usage_reachability_status: "unknown"` o `"no_static_import_observed"` según corresponda, sin afirmar inalcanzabilidad.

### 2.3 Estructura por dependencia extraída
Cada entrada del inventario de 4A debe incluir:
* `ecosystem`, `name`, `declared_req` (`null` si es transitiva), `locked_version` (`null` si falta lockfile).
* `dependency_kind`: `direct` | `transitive` | `dev` | `build` | `unknown`.
* `source_file`, `line_start`, `line_end`, `file_sha256`.
* `lockfile_inventory_status`: estado de fijación del archivo origen.
* `usage_reachability_status` y `usage_sites` (solo referencias directas en archivos fuente del proyecto).
* `dependency_edges`: lista de relaciones padre → hijo en el grafo de dependencias (p. ej. `rusqlite -> libsqlite3-sys`).

### 2.4 Garantías de 4A
* **100% offline y determinista:** orden estable por `(ecosystem, name, locked_version, source_file)`.
* **Sin mutar `events.jsonl`:** opera como capacidad de lectura determinista y puede reutilizar la caché AST en memoria.

---

## 3. Bloque 4B — Inteligencia de vulnerabilidades opt-in (`dependency_audit`)

El objetivo de 4B es cruzar el inventario exacto de 4A contra fuentes autoritativas **únicamente cuando el usuario o agente lo solicite explícitamente** (`dependency_audit` o `check_advisories: true`), manteniendo aislamiento de fallos y trazabilidad completa.

### 3.1 Restricciones estrictas del cliente HTTP
Para preservar la superficie mínima de ataque y compilación de `new-personal-mcp`:
* El cliente HTTP debe ser **síncrono y ligero**, basado exclusivamente en **`rustls`** (se puede evaluar `ureq` con características configuradas explícitamente).
* **Prohibido** introducir `tokio` únicamente para consultas de advisories.
* **Prohibido** introducir `openssl-sys` o depender de OpenSSL nativo del sistema.
* Deshabilitar `default-features` innecesarias cuando sea posible.
* Configurar **timeouts independientes de conexión y lectura por fuente** y **límites máximos de tamaño de respuesta** por petición.
* Mantener validación estricta de certificados TLS (prohibido deshabilitar verificación TLS).
* Prohibido ejecutar código o scripts del repositorio analizado (`cargo`, `npm`, `go`, `pip`).
* **Compuerta de aceptación previa a integrar 4B:** exigir una comparación explícita del impacto real en `Cargo.lock` (dependencias directas nuevas, dependencias transitivas nuevas y features TLS habilitadas).

### 3.2 Aislamiento de resultados y fallos por fuente
Las fuentes **OSV.dev** (`/v1/querybatch`), **CISA KEV** y **FIRST EPSS** (o un `advisory_bundle_path` offline validado por `sha256`) deben consultarse y evaluarse **de forma independiente**:
* **Un fallo o timeout en EPSS o CISA KEV no puede invalidar una vulnerabilidad confirmada por OSV.**
* El reporte debe incluir una sección `source_results` con una entrada por fuente:
  * `source` (`osv`, `cisa_kev`, `epss`, `offline_bundle`).
  * `source_status`: `VERIFIED_COMPLETE` | `INCONCLUSIVE` | `UNVERIFIED` | `NOT_QUERIED`.
  * `checked_at` (RFC3339 UTC; `null` si `NOT_QUERIED`).
  * `error_or_limitation` (`null` si fue exitosa).
  * `data_received` (resumen/conteo de registros efectivamente obtenidos).
* **Regla de veracidad:** nunca presentar una fuente como consultada si no se realizó efectivamente esa consulta (su estado obligatorio es `NOT_QUERIED`).
* **Cobertura global (`query_status`):**
  * `VERIFIED_COMPLETE`: todas las fuentes habilitadas respondieron sin error.
  * `PARTIAL_COVERAGE`: al menos una fuente clave (p. ej. OSV) respondió con éxito, pero otra fuente (p. ej. EPSS o CISA KEV) falló o no se consultó; los hallazgos confirmados por las fuentes exitosas **permanecen disponibles**.
  * `INCONCLUSIVE`: ninguna fuente autoritativa pudo completarse (ej. sin red y sin `advisory_bundle_path`).

### 3.3 Procedencia y reproducibilidad de advisories
Cada hallazgo reportado en 4B debe incluir, cuando estén disponibles:
* `source`, `advisory_id` (ej. `RUSTSEC-2026-0459`, `CVE-2026-119375`, `GHSA-...`).
* `dataset_id_or_version` (ej. versión/fecha del catálogo KEV, fecha del snapshot EPSS o hash del `advisory_bundle_path`).
* `source_updated_at` (fecha de última modificación reportada por la fuente), `checked_at`, `query_result`.
* `advisory_urls`, `limitations`.
* `package` (`ecosystem`, `name`, `locked_version`, `dependency_kind`, `source_file:L...`).
* `vulnerability_status`, `fix_status`, `query_status`.
* `affected_range`, `patched_versions` (`null` si no hay versión parcheada verificada, sin inventarla).
* `cvss_vector` / `cvss_score`, `epss_score` / `epss_percentile`, `cisa_kev`.
* `usage_reachability_status`, `usage_sites` (solo para directas) y `dependency_edges` (para transitivas).
* **Matriz de cobertura del reporte:** distingue capas examinadas (`Cargo.lock`, `package-lock.json`, `go.mod`/`go.sum`) de capas no examinadas (`OS packages`, `container base image`, `tree-sitter C grammars` → `INCONCLUSIVE` / `NOT APPLICABLE`).

### 3.4 Registro opcional en el conocimiento canónico
* Por defecto, `dependency_audit` es **de solo lectura** sobre `events.jsonl` y `knowledge.db`.
* Si el usuario o agente decide registrar un hallazgo confirmado mediante `spec_record` / `record_claim`, la evidencia se ancla al `source_file` y línea del lockfile/manifiesto conservando `checked_at`, `advisory_id` y `source`, sin alterar el ciclo de vigencia físico de bloques AST no relacionados.

---

## 4. Criterios de aceptación

### Bloque 4A (Inventario offline)
1. **`Cargo.lock` + `Cargo.toml`:** extrae versiones fijadas, deriva `dependency_kind` desde las raíces de `Cargo.toml` (`direct`, `dev`, `build`, `transitive`, o `unknown` si es ambigua), resuelve aliases `package = "..."` y mapea directas a `usage_sites` sin afirmar que `-` → `_` cubre todos los casos.
2. **`package-lock.json` + `package.json`:** extrae versiones fijadas, distingue `dependencies` vs `devDependencies`, y normaliza subrutas y paquetes scoped (`@scope/pkg/subpath` → `@scope/pkg`).
3. **`go.mod` + `go.sum`:** cruza ambos archivos para no presentar entradas históricas/huérfanas de `go.sum` como dependencias resueltas y resuelve imports mediante el prefijo de módulo de `go.mod`.
4. **Cero red y cero regresión:** `0` peticiones externas y todas las pruebas de Etapas 1–3 siguen pasando.

### Bloque 4B (Inteligencia de advisories opt-in)
1. **Opt-in estricto y cliente mínimo:** `profile_init` / `expand_context` realizan `0` peticiones externas; la auditoría de `Cargo.lock` tras integrar el cliente HTTP confirma ausencia de `tokio` y `openssl-sys`, usando únicamente `rustls` con timeouts y límite de tamaño.
2. **Aislamiento entre fuentes:** si OSV responde `VULNERABLE` y EPSS hace timeout, el reporte conserva el hallazgo de OSV como `VULNERABLE` + `PATCH_AVAILABLE` con `query_status: "PARTIAL_COVERAGE"`, registrando el timeout únicamente en la entrada de EPSS dentro de `source_results`.
3. **Caso de referencia de alcanzabilidad (fixture `libsqlite3-sys 0.30.1` + `chrono 0.4.46`):**
   * `rusqlite` aparece como dependencia `direct` con `usage_reachability_status: "direct_import_observed"` y `usage_sites` en `src/storage.rs`.
   * `libsqlite3-sys` (`0.30.1`) aparece como dependencia `transitive` con `usage_reachability_status: "transitive_or_indirect"`, relación estructural `rusqlite -> libsqlite3-sys` en `dependency_edges` (sin atribuir imports directos de `libsqlite3-sys` a `src/storage.rs`), `vulnerability_status: "VULNERABLE"`, `fix_status: "PATCH_AVAILABLE"`.
   * `chrono` (`0.4.46`) aparece como `vulnerability_status: "UNMAINTAINED"`, sin colapsar este estado con formatos no soportados ni errores de consulta.
