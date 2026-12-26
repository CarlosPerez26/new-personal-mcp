# Contrato Técnico de Etapa 3 — Integridad, Superficie y Cobertura del Conocimiento

Este documento define el contrato técnico de la **Etapa 3** de `new-personal-mcp`, derivado directamente de la línea base verificada en [STAGE3_GAP_REGISTER.md](STAGE3_GAP_REGISTER.md) (commit `bd9b257`) y en continuidad con [CAPABILITIES.md](CAPABILITIES.md), [MVP_CONTRACT.md](MVP_CONTRACT.md), [STAGE2_CONTRACT.md](STAGE2_CONTRACT.md) y [STAGE2B_CONTRACT.md](STAGE2B_CONTRACT.md).

**Regla de alcance y compatibilidad:**
* Ninguna regla de Etapa 3 reabre ni invalida los criterios ya aceptados de Etapa 2B.
* Todos los eventos históricos (`schema_version: 1`) de Etapas 1, 2 y 2B deben reconstruirse sin reinterpretación retroactiva ni migraciones destructivas.
* El orden obligatorio de implementación es **3A → 3B → 3C**.

---

## 1. Garantías transversales: separación de los tres ejes ortogonales

Para evitar que una limitación técnica del analizador se confunda con ausencia de conocimiento o con obsolescencia, toda proyección (`twin_sync`), inspección (`inspect_blocks`, `expand_context`) y consulta (`spec_query`) debe mantener separados **tres ejes independientes**:

| Eje | Valores canónicos | Qué responde |
| :--- | :--- | :--- |
| **1. Cobertura de investigación** (`investigation_coverage`) | `investigated` \| `partially_investigated` \| `not_investigated` | ¿Qué proporción del archivo o unidad cuenta con conocimiento interpretado (`claims` / `specs`)? |
| **2. Capacidad de extracción** (`extraction_capability`) | `supported` \| `partially_supported` \| `unsupported` \| `with_unresolved_references` | ¿El analizador determinista pudo extraer estructura y referencias del lenguaje? |
| **3. Vigencia del conocimiento** (`knowledge_validity`) | `fresh` \| `stale` \| `invalidated` | ¿El conocimiento registrado sigue correspondiendo al estado físico actual en disco? |

**Invariante epistémico transversal:** la ausencia de enlaces estáticos observados (`refs: 0`, `no_test_evidence_observed`) nunca puede presentarse ni registrarse automáticamente como ausencia demostrada de dependencias o de pruebas.

### 1.1 Reglas deterministas de derivación y agregación por archivo
1. **`investigation_coverage`:** cuentan como **conocimiento interpretado vigente** del archivo únicamente los `claims`, `logic_specs`, `failure_modes` y `state_machines` cuyo estado actual sea `analyzed` o `verified` (excluyendo `evidence_collected`, `hypothesis_pending`, `stale` e `invalidated`). Las `discrepancies` (`resolved`/`dismissed`) se conservan como antecedente de investigación puntual, pero no cuentan como conocimiento vigente ni cubren bloques. Un bloque extraído por `extract_file_blocks` solo se considera cubierto por una entidad vigente si existe **evidencia directa que lo respalde** en `spec_evidence` o `claim_evidence` mediante: (a) `evidence.symbol_identity == block.symbol_identity`, o (b) solapamiento de `[line_start, line_end]` en `evidence` dentro del mismo `file_path` (listar un bloque en `related_identities` sin evidencia propia no lo marca como cubierto). Se excluyen del denominador obligatorio bloques no comportamentales (`style_block`, `type_alias`, `interface`).
   * `not_investigated`: `0` entidades vigentes (`analyzed`/`verified`), `0` entidades en `hypothesis_pending`/`stale` y `0` discrepancias asociadas (las entidades `invalidated` no cuentan como cobertura vigente).
   * `partially_investigated`: existe al menos `1` entidad interpretada vigente o pendiente (`hypothesis_pending`/`stale`) o una discrepancia (`open`/`resolved`/`dismissed`), pero quedan bloques comportamentales sin evidencia de entidad vigente asociada, **o** existe alguna entidad en `hypothesis_pending`/`stale` o alguna `discrepancy` en `open`.
   * `investigated`: existe **al menos una** entidad interpretada vigente (`analyzed` o `verified`) asociada al archivo, todos los bloques comportamentales extraídos (si existen) cuentan con al menos una entidad interpretada vigente respaldada por evidencia directa, y no hay `hypothesis_pending`, `stale` ni `discrepancies` `open`. Esta exigencia aplica de forma uniforme tanto a archivos AST (incluidos archivos vacíos o de solo tipos sin bloques comportamentales) como a archivos no-AST sin bloques extraíbles.
2. **`extraction_capability`:** derivado de `FileBlocksReport` (`coverage: Option<CoverageReport>`, `unresolved_items`, `unresolved`) con **precedencia determinista estricta de arriba abajo**:
   1. `unsupported`: `coverage.is_none()` (extractor heurístico `block_extractor_v1`, ej. `.py`, que extrae bloques pero no referencias) **o** `cov.fallback_used == true`.
   2. `partially_supported`: `cov.syntax_error_nodes > 0` **o** `!cov.parsed_ok` (parseo AST parcial con errores sintácticos).
   3. `with_unresolved_references`: `cov.parsed_ok == true`, `cov.syntax_error_nodes == 0` y `!unresolved_items.is_empty()` (o `!unresolved.is_empty()`; incluye `.svelte` vía `svelte_script_v1` cuando contiene markup `<template>` no analizado estáticamente).
   4. `supported`: `coverage.is_some()`, `cov.parsed_ok == true`, `cov.syntax_error_nodes == 0`, `cov.fallback_used == false` y `unresolved_items.is_empty()`.
3. **`knowledge_validity`:** agregado sobre las entidades con ciclo de vigencia del archivo (`claims`, `logic_specs`, `failure_modes`, `state_machines`) y la deriva física (`drift_detected` en `twin_projections`); las `discrepancies` (`open`/`resolved`/`dismissed`) no alteran por sí mismas `knowledge_validity`:
   * Si `drift_detected` o existe al menos una entidad en estado `stale` → `stale`.
   * Si existe **al menos una** entidad con ciclo de vigencia asociada al archivo y **todas** están en estado `invalidated` (sin vigentes ni `stale`) → `invalidated`.
   * En otro caso (incluyendo cuando hay `0` entidades con ciclo de vigencia y `drift_detected == false`) → `fresh` (compatibilidad con `twin_projections.validity`).

---

## 2. Bloque 3A — Proyección integral del conocimiento (`twin_sync`)

**Brechas cubiertas:** `GAP-3-01`, `GAP-3-02`.

### 2.1 Fuentes canónicas proyectadas
Al ejecutar `twin_sync` sobre un archivo `target_file` (o `sync_all: true`), el motor debe consolidar todas las entidades asociadas al archivo en SQLite:
1. **`claims`** (incluyendo `block_spec` y `relations`).
2. **`logic_specs`** vinculadas por `symbol_identity` (`<target_file>::...`) o por `spec_evidence`.
3. **`failure_modes`** vinculados por `symbol_identity` o `spec_evidence`.
4. **`state_machines`** vinculadas por `symbol_identity` o `spec_evidence`.
5. **`discrepancies`** vinculadas por evidencia en `target_file` (tanto `open` como `resolved` / `dismissed`).

### 2.2 Contrato del documento gemelo (`<archivo>.md`)
* **Cabecera auditable:** declara `git_ref`, `file_sha256` y explícitamente los **tres ejes** (`investigation_coverage`, `extraction_capability`, `knowledge_validity`).
* **Separación estricta de vigencias:** el gemelo proyecta el conocimiento vigente (`analyzed`/`verified`) en la sección principal, separa explícitamente las entidades `stale` en una sección *"Conocimiento Obsoleto Pendiente de Reevaluación (`stale`)"* y aísla las entidades `invalidated` en una sección histórica *"Historial de Entidades Invalidadas (`invalidated`)"* (nunca contadas como vigentes).
* **Cero falsos negativos:** si `claims_count == 0` pero existe al menos una entidad de Etapa 2B (`logic_specs`, `failure_modes`, `state_machines` o `discrepancies`), el gemelo **prohíbe** emitir el mensaje de archivo sin conocimiento analizado y proyecta las entidades correspondientes con su ID, estado (`analyzed`, `verified`, `stale`, `invalidated`, `open`, `resolved`, `dismissed`), `verification_scope`, `verified_aspects` y `evidence_links`.
* **Representación canónica única:** el gemelo proyecta las entidades desde SQLite sin duplicar ni reescribir sus estados; si una entidad pertenece a varios archivos vía `related_identities` / `spec_evidence`, mantiene su único `spec_id` / `discrepancy_id`.
* **Respuesta JSON de `twin_sync`:** conserva compatibilidad con los campos existentes (`files`, `synced_count`, `claims_count`) y añade desglose explícito por entidad (`logic_specs_count`, `failure_modes_count`, `state_machines_count`, `discrepancies_count`, `investigation_coverage`, `extraction_capability`, `knowledge_validity`).

---

## 3. Bloque 3B — Superficie del sistema, brechas de pruebas y rigor probatorio

**Brechas cubiertas:** `GAP-3-03`, `GAP-3-04`, `GAP-3-05`.

### 3.1 Inventario de superficie del sistema (`system_surface`)
Se incorpora la extracción determinista de superficie observable (extensión estructurada de `panoramic_scan` con persistencia trazable), separando la **identidad/rol del artefacto físico** de las **observaciones de superficie extraídas** (un mismo archivo como `src/server/index.ts` tiene un único rol `entry_point` y puede emitir múltiples observaciones ancladas a archivo y línea):

* **Rol primario del artefacto físico (1 por archivo):** `manifest` (`package.json`, `Cargo.toml`, `pyproject.toml`, `go.mod`, `Dockerfile`) | `config` (`tsconfig.json`, `vite.config.*`, linters) | `entry_point` (`src/main.rs`, `src/server/index.ts`, `src/ui/main.ts`, `index.html`) | `persistence_artifact` (`*.db`, `*.sqlite`, `*.sqlite3`, ej. `studio.db`) | `source`.
* **Observaciones de superficie extraídas (0..N por archivo, con `file_path` y `line`):**
  * `env_var`: lecturas de variables de entorno (`process.env.X`, `std::env::var("X")`, `os.Getenv("X")`).
  * `http_endpoint`: rutas/métodos/puertos observables en handlers HTTP (observación heurística/AST, sin afirmar cobertura de ruteo dinámico).
  * `persistence_target`: rutas/DSNs de BD pasadas a drivers (`DatabaseSync(...)`, `SqliteConnection::open(...)`).
  * `io_boundary`: fronteras de red, sistema de archivos o subprocesos fuera de persistencia SQLite.
  * `runtime_dependency`: dependencias declaradas en los `manifests` (`dependencies`/`devDependencies`/`[dependencies]`) con su versión declarada.

### 3.2 Mapa de brechas de pruebas (`test_gaps`)
El análisis de cobertura de pruebas separa la relación estática, la ejecución declarada y la ejecución respaldada por artefacto mediante **5 estados no colapsables** (el estado `test_execution_observed` queda reservado para una futura capacidad donde el propio motor ejecute pruebas):
1. **`test_link_observed`**: al menos un archivo de pruebas detectado referencia o importa el módulo/símbolo en el grafo estático (demuestra vínculo estructural, **no** cobertura funcional).
2. **`test_execution_reported`**: el agente registró `verification_evidence_refs` con `provenance_kind: "agent_reported"` y `observed_result == "passed"` en el `commit_sha` vigente (procedencia declarativa, no observada por el motor).
3. **`test_execution_artifact_backed`**: el agente registró `verification_evidence_refs` con `provenance_kind: "artifact_backed"`, `observed_result == "passed"` y `artifact_path`/`artifact_sha256` verificados en disco por el motor en el `commit_sha` vigente.
4. **`no_test_evidence_observed`**: no se detectó enlace estático ni evidencia de ejecución registrada para el módulo (por ejemplo, `src/server/index.ts` o `src/ui/*.svelte` en `visual-data-studio`). Esto **no** demuestra ausencia de pruebas (p. ej. pruebas E2E HTTP por URL).
5. **`untested_confirmed`**: reservado únicamente cuando existe confirmación explícita (reporte de cobertura o registro humano/agente), nunca inferido por ausencia de referencia estática.

### 3.3 Ampliación retrocompatible de `resolve_discrepancy` y `spec_record`
* **`resolve_discrepancy`:**
  * Mantiene `resolution_status`: `"resolved"` | `"dismissed"`.
  * Añade campo opcional `resolution_kind`: `"code_fixed"` | `"acknowledged_limitation"` | `"false_positive"` | `"design_clarified"`.
  * Si se omite (o en eventos históricos previos a Etapa 3), se proyecta como `null` sin alterar ni rechazar eventos `schema_version: 1` existentes.
* **`spec_record` (`status: "verified"`):**
  * Mantiene `verification_basis`, `verification_scope` y `verified_aspects` para compatibilidad total con Etapa 2B.
  * Añade campo opcional estructurado `verification_evidence_refs` (array de objetos `{ provenance_kind, commit_sha, command, run_id, executed_at, test_file, test_name, observed_result, aspect, artifact_path?, artifact_sha256? }`). Dado que el motor no es un *test runner*, `provenance_kind` distingue:
    * `"agent_reported"`: procedencia declarativa estructurada (valida `test_file` en disco, `observed_result == "passed"` y `commit_sha == HEAD`); ningún campo declarativo (`run_id`, `executed_at`, `observed_result`) se interpreta como ejecución observada por el motor.
    * `"artifact_backed"`: exige `artifact_path` y `artifact_sha256` obligatorios, `observed_result == "passed"` y `commit_sha == HEAD`; el motor valida confinamiento seguro de ruta (`resolve_safe_read_path`), existencia del archivo y coincidencia exacta `sha256_file(artifact_path) == artifact_sha256` (rechazando si el archivo no existe, el hash es incorrecto o el artefacto fue modificado). Verificar la existencia y el hash del artefacto **no** demuestra automáticamente correspondencia semántica con `test_name` ni con el `aspect` declarado mientras no exista un parser específico por formato de reporte.

---

## 4. Bloque 3C — Integridad del análisis estático

**Brechas cubiertas:** `GAP-3-06`, `GAP-3-07`, `GAP-3-08`, `GAP-3-09`.

### 4.1 Transparencia de límites de extracción (`GAP-3-06`)
* `inspect_blocks` (por archivo) y `expand_context` (en nodos/advertencias) deben exponer explícitamente el estado de extracción de referencias:
  * `reference_extraction_status`: `"analyzed_ok"` | `"not_supported_for_references"` | `"partial_with_unresolved"` | `"none_found"`.
* Para archivos `.svelte`, el adaptador compuesto `svelte_script_v1` analiza `<script>` / `<script lang="ts">` con coordenadas exactas del archivo completo, pero cuando existe markup `<template>` fuera de `<script>` debe emitir un `UnresolvedItem` (`unsupported_construct`) y reportar `reference_extraction_status: "partial_with_unresolved"` (`extraction_capability: "with_unresolved_references"`). Para otros formatos sin adaptador sintáctico procesados por `block_extractor_v1` (p. ej. `.py`), `reference_extraction_status` debe ser `"not_supported_for_references"`.
* **Fuera de alcance:** implementar un parser AST completo del markup `<template>` de `.svelte`.

### 4.2 Corrección de clasificación TypeScript (`GAP-3-07`)
* En `TypeScriptAstAdapter` (`treesitter_ts_v1`), una `lexical_declaration` (`const`/`let`) **solo** genera un bloque con `kind: "function"` si su inicializador es `arrow_function` o `function_expression` (o equivalente funcional directo).
* Constantes inicializadas mediante `call_expression` o `new_expression` (ej. `const PORT = Number(...)`, `const server = http.createServer(...)`, `const app = mount(...)`) no deben recibir identidad `#function`.

### 4.3 Resolución de instanciación y métodos de instancia en TypeScript (`GAP-3-08`)
* Cuando un archivo importa una clase (ej. `import { StudioDatabase } from './db.ts'`, incluyendo rutas con extensión `.ts`/`.js` explícita) y ejecuta `new StudioDatabase(...)` o `const db = new StudioDatabase(...)`:
  1. `new StudioDatabase(...)` enlaza hacia `StudioDatabase#class` / `StudioDatabase.constructor#method`.
  2. Las invocaciones locales inequívocas `db.metodo(...)` sobre esa instancia enlazan hacia `StudioDatabase.metodo#method` en `expand_context`.
  3. Casos polimórficos, reasignados o dinámicos permanecen sin resolver (y se reportan en `unresolved` si aplica), nunca se fuerzan por coincidencia nominal.

### 4.4 Normalización y reducción de ruido en `static_references` (`GAP-3-09`)
* En expresiones encadenadas largas o multilínea (ej. `Buffer.concat(chunks).toString('utf8').trim`), el extractor acota/normaliza el identificador de referencia en lugar de emitir el texto crudo multilínea como nodo del grafo.
* Las llamadas a primitivas/builtins estándar (`console.log`, `Number`, `JSON.stringify`, etc.) se etiquetan o filtran de modo que no desplacen a los símbolos del proyecto ni saturen `expand_context`.

---

## 5. Criterios de aceptación de Etapa 3

Para dar por cerrada la Etapa 3 (tras implementar 3A → 3B → 3C en incrementos TDD):

1. **Bloque 3A (`twin_sync`):** sobre un archivo con `claims_count == 0` y entidades Etapa 2B (`logic_spec`, `failure_mode`, `state_machine`, `discrepancy`), `twin_sync` proyecta todas ellas con sus IDs, estados (separando `stale` e `invalidated` del conocimiento vigente) y los tres ejes ortogonales, y la reconstrucción desde `events.jsonl` conserva la proyección.
2. **Bloque 3B (`system_surface`, `test_gaps`, rigor probatorio):**
   * En un repositorio tipo `visual-data-studio`, clasifica por rol primario `manifest` (`package.json`), `config` (`tsconfig.json`, `vite.config.ts`), `entry_point` (`index.html`, `src/server/index.ts`, `src/ui/main.ts`) y `persistence_artifact` (`studio.db`), y extrae las observaciones `env_var` (`PORT`, `VDS_DB_PATH`), `http_endpoint` (`/api/*`), `persistence_target`, `io_boundary` y `runtime_dependency`.
   * `test_gaps` distingue `test_link_observed` (`tests/schema_and_db.test.ts` ↔ `src/server/db.ts`) de `test_execution_reported` y `test_execution_artifact_backed`, clasifica `src/server/index.ts` y `src/ui/*.svelte` como `no_test_evidence_observed` (sin marcarlos como "ausencia demostrada"), y reserva `untested_confirmed` para confirmación explícita.
   * `resolve_discrepancy` soporta `resolution_kind` opcional y `spec_record` soporta `verification_evidence_refs` estructurado (`provenance_kind`, `commit_sha`, `command`, `run_id`/`executed_at`, `test_file`, `test_name`, `observed_result`, `aspect`, `artifact_path?`, `artifact_sha256?`) sin romper eventos históricos de Etapa 2B.
3. **Bloque 3C (integridad estática):**
   * `App.svelte` (con `<template>`) reporta `reference_extraction_status: "partial_with_unresolved"` (`extraction_capability: "with_unresolved_references"`) y aviso explícito en `unresolved_items` / `warnings`.
   * `const PORT = Number(...)` y `const server = http.createServer(...)` no reciben identidad `#function`.
   * `expand_context` sobre `StudioDatabase#class` / `StudioDatabase.createTable#method` resuelve la relación entrante desde `src/server/index.ts` (`new StudioDatabase(...)` / `db.createTable(...)`), sin cadenas multilínea crudas en `static_references`.
4. **Cero regresiones y verificación de campo:** las 40 pruebas previas de integración + las nuevas pruebas de Etapa 3 pasan al 100%, los transportes (`stdio`, `Streamable HTTP`, `CLI`) y Docker siguen operativos, y una segunda pasada de validación sobre `visual-data-studio` confirma el cierre de `GAP-3-01` a `GAP-3-09`.
