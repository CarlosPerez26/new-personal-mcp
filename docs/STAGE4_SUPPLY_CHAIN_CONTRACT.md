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
| **1. Inventario y fijación** (`lockfile_inventory_status`) | `pinned_in_lockfile` \| `ambiguous_multiple_lockfiles` \| `unsupported_lockfile_format` \| `partial_manifest_only` \| `manifest_only_unpinned` \| `no_manifests_detected` | ¿Existen manifiestos/lockfiles legibles con fijación inequívoca? |
| **2. Alcanzabilidad estructural** (`usage_reachability_status`) | `direct_import_observed` \| `transitive_or_indirect` \| `no_static_import_observed` \| `unknown` | ¿Se observan `imports` hacia un paquete directo en AST o únicamente relación transitiva en el grafo de paquetes? |

#### Precedencia y agregación de `lockfile_inventory_status` (unidad vs. repositorio)
Todo reporte de 4A conserva el estado individual por unidad de manifiesto/ecosistema (`manifest_units`) y deriva el estado agregado del repositorio (`lockfile_inventory_status`) mediante **precedencia determinista**:
1. **Por unidad de manifiesto:**
   * `ambiguous_multiple_lockfiles`: coexisten múltiples lockfiles incompatibles para una misma unidad de manifiesto (para `package.json`: combinaciones como `package-lock.json` + `yarn.lock`, `package-lock.json` + `pnpm-lock.yaml`, `yarn.lock` + `pnpm-lock.yaml` o los tres; para `pyproject.toml`: `poetry.lock` + `uv.lock`). Esta detección es una **señal de ambigüedad** por archivos competidores o residuales, **no** prueba de que todos estén activos en la instalación. **El motor no asume cuál gobierna**, conserva el inventario/metadato de cada lockfile detectado y **prohíbe** declarar `pinned_in_lockfile`.
   * `pinned_in_lockfile`: un único lockfile completo soportado en 4A v1 (`Cargo.lock`, o `package-lock.json` sin otro lockfile competidor) presente y parseado sin errores.
   * `unsupported_lockfile_format`: manifiesto presente (p. ej. `package.json` con `yarn.lock`/`pnpm-lock.yaml`, o `pyproject.toml` con `poetry.lock`/`uv.lock`) cuyo único lockfile reconocido queda fuera de 4A v1. **El motor debe seguir extrayendo las dependencias directas del manifiesto con `resolved_version: null`**, sin ocultarlas.
   * `partial_manifest_only`: artefactos que no garantizan por sí solos un grafo transitivo completo resuelto sin ejecutar herramientas externas (p. ej. **`go.mod` + `go.sum`**, `go.work`, o `requirements.txt`). Conserva `declared_requirement` y `checksum_observed` con `resolved_version: null` sin declarar `pinned_in_lockfile`.
   * `manifest_only_unpinned`: manifiesto presente (`Cargo.toml`, `package.json`, `go.mod`) sin ningún lockfile ni `go.sum` asociado.
   * `no_manifests_detected`: ausencia total de manifiestos o lockfiles reconocidos.
2. **Agregación a nivel de repositorio:**
   * `0` unidades detectadas → `no_manifests_detected`.
   * Si alguna unidad tiene `ambiguous_multiple_lockfiles` y no todas comparten otro único estado homogéneo → si todas son `ambiguous_multiple_lockfiles`, ese estado; si es mixto con otras unidades, `partial_manifest_only` conservando `ambiguous_multiple_lockfiles` en la unidad afectada.
   * Todas las unidades en `pinned_in_lockfile` → `pinned_in_lockfile`.
   * Todas las unidades comparten el mismo estado no fijado (`unsupported_lockfile_format`, `partial_manifest_only` o `manifest_only_unpinned`) → ese estado.
   * Combinación mixta entre ecosistemas/unidades (p. ej. `Cargo.lock` fijado + `package.json`/`yarn.lock` no soportado, o `Cargo.lock` + `go.mod`/`go.sum`) → `partial_manifest_only`, conservando explícitamente el detalle por unidad y `unsupported_lockfiles_detected`.

### 1.2 Dimensiones independientes de estado en 4B

Se prohíbe colapsar afectación, disponibilidad de parche y cobertura de consulta en un solo campo `advisory_status`. Tampoco se permite usar `UNSUPPORTED` ni `UNMAINTAINED` para mezclar paquetes sin mantenimiento, paquetes obsoletos (`DEPRECATED`), advisories de soundness (`UNSOUND`), formatos no soportados y consultas fallidas. Toda evaluación de 4B debe reportar **tres campos ortogonales**:

| Dimensión | Valores canónicos | Qué responde |
| :--- | :--- | :--- |
| **1. Estado de afectación** (`vulnerability_status`) | `VULNERABLE` \| `UNSOUND` \| `POTENTIALLY_VULNERABLE` \| `UNMAINTAINED` \| `DEPRECATED` \| `NO_KNOWN_ADVISORY` \| `UNKNOWN` | ¿La versión evaluada presenta vulnerabilidad, problema de soundness, abandono o deprecación? |
| **2. Estado de corrección** (`fix_status`) | `PATCH_AVAILABLE` \| `NO_PATCH_PUBLISHED` \| `UNKNOWN` \| `NOT_APPLICABLE` | ¿Existe una versión corregida verificada en las fuentes consultadas? |
| **3. Estado de consulta** (`query_status`) | `VERIFIED_COMPLETE` \| `PARTIAL_COVERAGE` \| `INCONCLUSIVE` \| `UNVERIFIED` \| `NOT_QUERIED` | ¿Qué cobertura efectiva tuvo la consulta respecto a `sources_requested`? |

#### Precedencia determinista para derivar `vulnerability_status` por paquete
El reporte conserva todas las clasificaciones individuales en `findings` / `source_results` y deriva el `vulnerability_status` agregado del paquete según esta **precedencia estricta de arriba abajo** (el fallo de una fuente secundaria nunca degrada un hallazgo confirmado por otra fuente):
1. **`VULNERABLE`:** al menos una fuente completada confirma un advisory de vulnerabilidad que afecta a la versión evaluada.
2. **`UNSOUND`:** no hay `VULNERABLE` confirmado, pero existe un advisory explícito de seguridad/soundness (p. ej. RustSec `unsound`); no se interpreta ni reporta como abandono (`UNMAINTAINED`).
3. **`POTENTIALLY_VULNERABLE`:** ninguna fuente confirma `VULNERABLE` ni `UNSOUND`, pero al menos una fuente completada reporta exposición potencial o rango sin fijar.
4. **`UNMAINTAINED`:** no aplica vulnerabilidad/soundness y existe evidencia explícita de abandono o falta de mantenimiento.
5. **`DEPRECATED`:** no aplica vulnerabilidad/soundness/abandono y el paquete está marcado explícitamente como obsoleto o desaconsejado.
6. **`NO_KNOWN_ADVISORY`:** al menos la fuente primaria de vulnerabilidades solicitada (`osv` u `offline_bundle`) completó sin error y no se encontraron advisories coincidentes.
7. **`UNKNOWN`:** ninguna fuente primaria de vulnerabilidades pudo completarse (`query_status` en `INCONCLUSIVE`, `UNVERIFIED` o `NOT_QUERIED`).

#### Separación estricta entre `UNMAINTAINED`, `DEPRECATED` y `UNSOUND`
* **`UNMAINTAINED`:** requiere **evidencia explícita de abandono o falta de mantenimiento** (p. ej. advisory RustSec/OSV con categoría explícita `unmaintained` o metadato explícito de repositorio archivado/sin mantenedores en la fuente consultada). **Nunca** se infiere por antigüedad, ausencia de commits o falta de versiones recientes.
* **`DEPRECATED`:** el paquete está marcado explícitamente como obsoleto o desaconsejado (p. ej. campo `deprecated` en `package-lock.json` o metadato de deprecación del registro), **sin** implicar ni demostrar abandono (`UNMAINTAINED`) ni vulnerabilidad confirmada (`VULNERABLE`).
* **`UNSOUND`:** advisory explícito de seguridad/soundness (p. ej. RustSec `unsound`); constituye un defecto de soundness/seguridad en la versión afectada, **sin** demostrar abandono ni equivaler automáticamente a `UNMAINTAINED`.
* Cada clasificación debe registrar `evidence_source`, `advisory_id` (si aplica) y `checked_at` (o `file_sha256` si proviene del lockfile local).

#### Regla de cobertura de `query_status` (`sources_requested` vs `sources_completed`)
`query_status` se evalúa **estrictamente respecto a `sources_requested`** (las fuentes solicitadas en esa invocación, p. ej. `["osv"]` o `["osv", "cisa_kev", "epss"]`), no respecto a todas las fuentes que el motor podría consultar:
* **`NOT_QUERIED`:** `sources_requested` está vacío (ej. inventario offline 4A).
* **`VERIFIED_COMPLETE`:** `sources_requested` no está vacío y `sources_completed == sources_requested` (si el usuario solicitó únicamente `["osv"]` y OSV respondió con éxito, `query_status` es `VERIFIED_COMPLETE`; las fuentes no solicitadas permanecen `NOT_QUERIED` en `source_results`).
* **`PARTIAL_COVERAGE`:** `sources_completed` es no vacío pero subconjunto estricto de `sources_requested`, y al menos una fuente primaria de vulnerabilidades (`osv` u `offline_bundle`) completó con éxito.
* **`INCONCLUSIVE`:** `sources_requested` no está vacío y `sources_completed` está vacío (o ninguna fuente primaria de vulnerabilidades completó).

#### Combinaciones válidas y reglas de coherencia
* Una versión afectada por OSV con parche publicado mientras EPSS hizo timeout se expresa como `vulnerability_status: "VULNERABLE"` + `fix_status: "PATCH_AVAILABLE"` + `query_status: "PARTIAL_COVERAGE"`.
* Un paquete explícitamente `unmaintained` sin CVE adicional se expresa como `vulnerability_status: "UNMAINTAINED"` + `fix_status: "NO_PATCH_PUBLISHED"` (o `"UNKNOWN"`) + `query_status: "VERIFIED_COMPLETE"`.
* Un paquete con `deprecated` en `package-lock.json` y sin evidencia de abandono ni CVE se expresa como `vulnerability_status: "DEPRECATED"` + `fix_status: "NOT_APPLICABLE"` (o `"UNKNOWN"`).
* Un paquete con advisory `unsound` y sin evidencia de abandono se expresa como `vulnerability_status: "UNSOUND"` (conservando `fix_status` según haya versión corregida publicada).
* Si `vulnerability_status == "NO_KNOWN_ADVISORY"` y `query_status == "VERIFIED_COMPLETE"`, entonces `fix_status == "NOT_APPLICABLE"`.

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
| **Primera implementación (4A v1)** | `Go` | `go.sum` (solo checksums) | `go.mod` | **Regla estricta de Go v1:** sin ejecutar `go`, el motor **no** intenta reconstruir resolución MVS ni afirmar versiones resueltas: `declared_requirement` = requisito en `go.mod` (`require` directo/`// indirect`), `checksum_observed` = checksums en `go.sum`, **`resolved_version` = siempre `null` en Go v1** y `lockfile_inventory_status = "partial_manifest_only"`. Conserva explícitamente las directivas `exclude` (sin eliminar silenciosamente la entrada ni afirmar resolución) y `replace` (`local_replace_path` o `replace_target`). Si existe `go.work`, registra el workspace y su limitación sin ejecutar `go`. |
| **Extensiones posteriores** | `npm` | `pnpm-lock.yaml`, `yarn.lock` | `package.json` | Fuera de 4A v1; si aparecen sin `package-lock.json`, reportar `unsupported_lockfile_format` y **conservar las dependencias directas declaradas en `package.json`** (`resolved_version: null`). Si coexisten con `package-lock.json`, aplicar `ambiguous_multiple_lockfiles` y conservar el inventario de cada archivo sin asumir cuál gobierna. |
| **Extensiones posteriores** | `PyPI` | `poetry.lock`, `uv.lock` | `pyproject.toml` | Fuera de 4A v1; hasta implementarse, reportar `unsupported_lockfile_format` y conservar las dependencias directas de `pyproject.toml` cuando sean legibles (`resolved_version: null`). |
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
   * **Limitación actual de AST (`.py`):** mientras Python no disponga de adaptador Tree-sitter en `src/ast.rs` (actualmente cae en `block_extractor_v1` con `reference_extraction_status: "not_supported_for_references"`), toda dependencia Python debe reportar `usage_reachability_status: "unknown"` y **nunca** `"no_static_import_observed"`.
   * Prohibido asumir equivalencias como `scikit-learn` ≡ `sklearn`, `Pillow` ≡ `PIL` o `PyYAML` ≡ `yaml` sin evidencia de un mapeo explícito.

### 2.3 Estructura por dependencia extraída
Cada entrada del inventario de 4A debe incluir:
* `ecosystem`, `name`, `declared_requirement` (`null` si es transitiva), `checksum_observed` (opcional; checksum/hash verificado en `go.sum` o lockfile si aplica), **`resolved_version`** (nombre canónico único en 4A y 4B; `null` si falta lockfile, hay ambigüedad entre múltiples lockfiles o en Go v1).
* `dependency_kind`: `direct` | `transitive` | `dev` | `build` | `unknown`.
* `source_file`, `line_start`, `line_end`, `file_sha256`.
* `lockfile_inventory_status`: estado de fijación de la unidad/archivo origen.
* `usage_reachability_status` y `usage_sites` (solo referencias directas en archivos fuente del proyecto).
* `dependency_edges`: lista de relaciones padre → hijo en el grafo de dependencias (p. ej. `rusqlite -> libsqlite3-sys`).

### 2.4 Garantías de 4A
* **100% offline y determinista:** orden estable por `(ecosystem, name, resolved_version, source_file)`.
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
* **Cobertura global (`query_status`) respecto a `sources_requested` y `sources_completed`:**
  * El reporte declara explícitamente `sources_requested` y `sources_completed`.
  * `VERIFIED_COMPLETE`: `sources_requested` es no vacío y `sources_completed == sources_requested` (p. ej. si solo se solicitó `["osv"]` y respondió sin error).
  * `PARTIAL_COVERAGE`: `sources_completed` es subconjunto estricto no vacío de `sources_requested` y al menos una fuente primaria (`osv` u `offline_bundle`) completó; los hallazgos confirmados por las fuentes exitosas **permanecen disponibles** con `vulnerability_status` derivado por la precedencia de la Sección 1.2.
  * `INCONCLUSIVE`: ninguna fuente primaria de vulnerabilidades de `sources_requested` pudo completarse (ej. sin red y sin `advisory_bundle_path`).

### 3.3 Procedencia y reproducibilidad de advisories
Cada hallazgo reportado en 4B debe incluir, cuando estén disponibles:
* `source`, `advisory_id` (ej. `RUSTSEC-2026-0459`, `CVE-2026-119375`, `GHSA-...`).
* `dataset_id_or_version` (ej. versión/fecha del catálogo KEV, fecha del snapshot EPSS o hash del `advisory_bundle_path`).
* `source_updated_at` (fecha de última modificación reportada por la fuente), `checked_at`, `query_result`.
* `advisory_urls`, `limitations`.
* `package` (`ecosystem`, `name`, `resolved_version`, `dependency_kind`, `source_file:L...`).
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

### Bloque 4A (Inventario offline — fixtures obligatorios)
1. **Rust con `Cargo.lock` + `Cargo.toml`:** extrae `resolved_version` fijada (`pinned_in_lockfile`), deriva `dependency_kind` desde las raíces de `Cargo.toml` (`direct`, `dev`, `build`, `transitive`, o `unknown` si es ambigua) y mapea directas a `usage_sites` sin asumir `-` → `_` universalmente.
2. **Rust con alias `package = "..."` y `[lib] name` diferente:** resuelve correctamente el crate importado mediante el alias declarado y el nombre de `[lib]`, sin depender de la transformación nominal `-` → `_`.
3. **npm con `package-lock.json` + `package.json`:** extrae `resolved_version` fijada (`pinned_in_lockfile`), distingue `dependencies` vs `devDependencies`, y normaliza subrutas y paquetes scoped (`@scope/pkg/subpath` → `@scope/pkg`).
4. **npm con `yarn.lock` sin `package-lock.json`:** reporta `unsupported_lockfile_format` en la unidad, conserva las dependencias directas de `package.json` con `resolved_version: null` y no oculta la existencia de dependencias.
5. **npm con `package-lock.json` + `yarn.lock`, y con `package-lock.json` + `pnpm-lock.yaml` simultáneamente:** en ambos casos detecta `ambiguous_multiple_lockfiles` como señal de ambigüedad, conserva el inventario/metadato de cada archivo detectado, **no** asume cuál gobierna la instalación y **prohíbe** declarar `pinned_in_lockfile`.
6. **Go con `go.mod` y `go.sum`:** registra `declared_requirement` (`go.mod`), `checksum_observed` (`go.sum`), **`resolved_version: null`** y `lockfile_inventory_status: "partial_manifest_only"`, sin presentar entradas huérfanas de `go.sum` como resueltas y resolviendo imports mediante el prefijo de módulo de `go.mod`.
7. **Go con múltiples directivas `replace` y `exclude`:** conserva todas las directivas `exclude` y `replace` (`local_replace_path` / `replace_target`) sin afirmar resolución MVS ni inventar versiones externas.
8. **Go workspace (`go.work`) con varios módulos:** detecta todos los módulos del workspace, reporta `partial_manifest_only` con limitación explícita de MVS no verificado y no ejecuta `go`.
9. **Repositorio multi-manifiesto mixto (agregación):** repositorio con una unidad fijada (`Cargo.lock` → `pinned_in_lockfile`) y otra ambigua (`package.json` + `package-lock.json` + `yarn.lock` → `ambiguous_multiple_lockfiles`) conserva ambos estados por unidad y agrega a nivel de repositorio como `partial_manifest_only`.
10. **Cero red y cero regresión:** `0` peticiones externas y todas las pruebas de Etapas 1–3 siguen pasando.

### Bloque 4B (Inteligencia de advisories opt-in — fixtures obligatorios)
1. **Opt-in estricto y cliente mínimo:** `profile_init` / `expand_context` realizan `0` peticiones externas; la auditoría de `Cargo.lock` tras integrar el cliente HTTP confirma ausencia de `tokio` y `openssl-sys`, usando únicamente `rustls` con timeouts y límite de tamaño.
2. **Aislamiento entre fuentes:** si `sources_requested = ["osv", "epss"]`, OSV responde `VULNERABLE` y EPSS hace timeout, el reporte conserva el hallazgo de OSV como `VULNERABLE` + `PATCH_AVAILABLE` con `query_status: "PARTIAL_COVERAGE"`, registrando el timeout únicamente en EPSS dentro de `source_results`.
3. **Alcanzabilidad transitiva (`rusqlite` + `libsqlite3-sys 0.30.1`):**
   * `rusqlite` aparece como `direct` con `direct_import_observed` y `usage_sites` en `src/storage.rs`.
   * `libsqlite3-sys` (`0.30.1`) aparece como `transitive` con `transitive_or_indirect`, arista `rusqlite -> libsqlite3-sys` en `dependency_edges` (sin atribuir imports directos a `src/storage.rs`), `vulnerability_status: "VULNERABLE"`, `fix_status: "PATCH_AVAILABLE"`.
4. **Paquete `deprecated` sin evidencia de abandono:** clasifica como `vulnerability_status: "DEPRECATED"`, nunca como `UNMAINTAINED` ni `VULNERABLE`.
5. **Advisory `unsound` sin evidencia de abandono:** clasifica como `vulnerability_status: "UNSOUND"`, conservando `fix_status` y nunca reportándolo como abandono (`UNMAINTAINED`).
6. **Paquete explícitamente `unmaintained` (p. ej. `chrono 0.4.46` con `RUSTSEC-2026-0543`):** clasifica como `vulnerability_status: "UNMAINTAINED"` con `evidence_source` y `advisory_id` explícitos, sin inferir abandono por antigüedad.
