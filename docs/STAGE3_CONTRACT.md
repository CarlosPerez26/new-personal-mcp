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
1. **`investigation_coverage`:** cuentan como entidades interpretadas asociadas al archivo los `claims` (`status != "evidence_collected"`), `logic_specs`, `failure_modes`, `state_machines` y `discrepancies`. Su mera existencia no implica cobertura completa:
   * `not_investigated`: `0` entidades interpretadas vigentes (las entidades `invalidated` no cuentan como cobertura vigente).
   * `partially_investigated`: existe al menos `1` entidad interpretada, pero quedan bloques extraídos por `extract_file_blocks` sin entidad interpretada vigente asociada, **o** existe alguna entidad en `hypothesis_pending`/`stale` o alguna `discrepancy` en `open`.
   * `investigated`: todos los bloques extraídos del archivo cuentan con al menos una entidad interpretada vigente (`analyzed` o `verified`), sin `hypothesis_pending`, `stale` ni `discrepancies` `open` (para archivos no-AST sin bloques extraíbles, requiere al menos 1 entidad interpretada vigente y ninguna `open`/`stale`).
2. **`extraction_capability`:** derivado directamente de `extract_file_blocks`:
   * `unsupported`: el analizador usado no soporta extracción de referencias (ej. `.svelte` en `block_extractor_v1`).
   * `with_unresolved_references`: extractor AST soportado con `unresolved_items` no vacío o errores de sintaxis.
   * `partially_supported`: extractor AST soportado sin errores sintácticos, pero con limitaciones declaradas.
   * `supported`: extractor AST soportado (`treesitter_*_v1`) sin `unresolved_items` ni errores sintácticos.
3. **`knowledge_validity`:** agregado sobre **todas** las entidades del archivo (`claims`, `logic_specs`, `failure_modes`, `state_machines`) y la deriva física (`drift_detected` en `twin_projections`):
   * Si todas las entidades asociadas están `invalidated` (y no hay vigentes ni `stale`) → `invalidated`.
   * Si `drift_detected` o existe al menos una entidad en estado `stale` → `stale`.
   * En otro caso → `fresh`.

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
Se incorpora la extracción determinista de superficie observable (extensión estructurada de `panoramic_scan` con persistencia trazable), separando estrictamente la naturaleza de cada elemento en **8 categorías disjuntas**:

| Categoría | Qué incluye | Regla de separación |
| :--- | :--- | :--- |
| **`manifests`** | `package.json`, `Cargo.toml`, `pyproject.toml`, `go.mod`, `Dockerfile`. | Declaran identidad, scripts y dependencias del paquete; separados de `configs` y `entry_points`. |
| **`configs`** | `tsconfig.json`, `vite.config.*`, linters y configuraciones de build. | Excluye manifiestos, puntos de entrada y archivos de datos. |
| **`entry_points`** | `src/main.rs`, `src/server/index.ts`, `src/ui/main.ts`, `index.html`. | Puntos de arranque ejecutables o raíz web (`index.html` es entrada, no config ni manifiesto). |
| **`persistence`** | `*.db`, `*.sqlite`, `*.sqlite3`, rutas de BD pasadas a drivers (`DatabaseSync(...)`, `SqliteConnection::open(...)`). | Nunca mezclar archivos de datos/estado (ej. `studio.db`) dentro de `configs` ni `runtime_dependencies`. |
| **`env_vars`** | Lecturas observables de variables de entorno (`process.env.X`, `std::env::var("X")`, `os.Getenv("X")`). | Registra nombre, archivo y línea. |
| **`http_endpoints`** | Rutas/métodos/puertos observables en handlers HTTP (ej. `req.method === 'GET' && url === '/api/tables'`). | Declarados como observación heurística/AST con archivo y línea, sin afirmar cobertura completa de ruteo dinámico. |
| **`io_boundaries`** | Puntos de contacto con red, sistema de archivos o subprocesos fuera de persistencia SQLite. | Referencia exacta al símbolo/archivo de origen. |
| **`runtime_dependencies`** | Dependencias declaradas en los `manifests` (`dependencies`/`devDependencies`/`[dependencies]`). | Extraídas del manifiesto con su versión declarada; separadas de `configs` y `persistence`. |

### 3.2 Mapa de brechas de pruebas (`test_gaps`)
El análisis de cobertura de pruebas separa la relación estática de la evidencia de ejecución real mediante **4 estados no colapsables**:
1. **`test_link_observed`**: al menos un archivo de pruebas detectado referencia o importa el módulo/símbolo en el grafo estático (demuestra vínculo estructural, **no** cobertura funcional).
2. **`test_execution_observed`**: existe evidencia estructurada de ejecución real (`verification_evidence_refs` con `observed_result == "passed"` en el `commit_sha` vigente) respaldando ese módulo/símbolo.
3. **`no_test_evidence_observed`**: no se detectó enlace estático ni evidencia de ejecución registrada para el módulo (por ejemplo, `src/server/index.ts` o `src/ui/*.svelte` en `visual-data-studio`). Esto **no** demuestra ausencia de pruebas (p. ej. pruebas E2E HTTP por URL).
4. **`untested_confirmed`**: reservado únicamente cuando existe confirmación explícita (reporte de cobertura o registro humano/agente), nunca inferido por ausencia de referencia estática.

### 3.3 Ampliación retrocompatible de `resolve_discrepancy` y `spec_record`
* **`resolve_discrepancy`:**
  * Mantiene `resolution_status`: `"resolved"` | `"dismissed"`.
  * Añade campo opcional `resolution_kind`: `"code_fixed"` | `"acknowledged_limitation"` | `"false_positive"` | `"design_clarified"`.
  * Si se omite (o en eventos históricos previos a Etapa 3), se proyecta como `null` sin alterar ni rechazar eventos `schema_version: 1` existentes.
* **`spec_record` (`status: "verified"`):**
  * Mantiene `verification_basis`, `verification_scope` y `verified_aspects` para compatibilidad total con Etapa 2B.
  * Añade campo opcional estructurado `verification_evidence_refs` (array de objetos `{ commit_sha, command, run_id, executed_at, test_file, test_name, observed_result, aspect }`), validando estructura, existencia segura de `test_file` en disco, `observed_result == "passed"` y coincidencia de `commit_sha` con `HEAD`, sin asumir que un texto libre `verification_basis` demuestra una ejecución.

---

## 4. Bloque 3C — Integridad del análisis estático

**Brechas cubiertas:** `GAP-3-06`, `GAP-3-07`, `GAP-3-08`, `GAP-3-09`.

### 4.1 Transparencia de límites de extracción (`GAP-3-06`)
* `inspect_blocks` (por archivo) y `expand_context` (en nodos/advertencias) deben exponer explícitamente el estado de extracción de referencias:
  * `reference_extraction_status`: `"analyzed_ok"` | `"not_supported_for_references"` | `"partial_with_unresolved"` | `"none_found"`.
* Para archivos `.svelte` (u otros formatos procesados por `block_extractor_v1` sin parser de referencias), `reference_extraction_status` debe ser `"not_supported_for_references"`, generando un elemento en `unresolved_items` y una advertencia explícita en `warnings` cuando contengan `<script>` u otras secciones no analizadas.
* **Fuera de alcance en 3C:** implementar un parser Tree-sitter completo para `.svelte`.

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
   * En un repositorio tipo `visual-data-studio`, clasifica por separado `manifests` (`package.json`), `configs` (`tsconfig.json`, `vite.config.ts`), `entry_points` (`index.html`, `src/server/index.ts`, `src/ui/main.ts`), `persistence` (`studio.db`), `env_vars` (`PORT`, `VDS_DB_PATH`), `http_endpoints` (`/api/*`) y `runtime_dependencies`.
   * `test_gaps` distingue `test_link_observed` (`tests/schema_and_db.test.ts` ↔ `src/server/db.ts`) de `test_execution_observed`, clasifica `src/server/index.ts` y `src/ui/*.svelte` como `no_test_evidence_observed` (sin marcarlos como "ausencia demostrada"), y reserva `untested_confirmed` para confirmación explícita.
   * `resolve_discrepancy` soporta `resolution_kind` opcional y `spec_record` soporta `verification_evidence_refs` estructurado (`commit_sha`, `command`, `run_id`/`executed_at`, `test_file`, `test_name`, `observed_result`, `aspect`) sin romper eventos históricos de Etapa 2B.
3. **Bloque 3C (integridad estática):**
   * `App.svelte` reporta `reference_extraction_status: "not_supported_for_references"` y aviso explícito en `unresolved_items` / `warnings`.
   * `const PORT = Number(...)` y `const server = http.createServer(...)` no reciben identidad `#function`.
   * `expand_context` sobre `StudioDatabase#class` / `StudioDatabase.createTable#method` resuelve la relación entrante desde `src/server/index.ts` (`new StudioDatabase(...)` / `db.createTable(...)`), sin cadenas multilínea crudas en `static_references`.
4. **Cero regresiones y verificación de campo:** las 40 pruebas previas de integración + las nuevas pruebas de Etapa 3 pasan al 100%, los transportes (`stdio`, `Streamable HTTP`, `CLI`) y Docker siguen operativos, y una segunda pasada de validación sobre `visual-data-studio` confirma el cierre de `GAP-3-01` a `GAP-3-09`.
