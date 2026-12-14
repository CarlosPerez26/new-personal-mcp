# Registro de Brechas de Etapa 3 — `STAGE3_GAP_REGISTER.md`

Este documento convierte los hallazgos observados durante la validación de campo de `new-personal-mcp` (commit `508b287544a5b88e5593df648b1d3ae3b8a79314`) sobre `CarlosPerez26/visual-data-studio` (commit `06449cc7b2953e9c0bff44009a7522976f95fce3`) en una línea base verificable previa a la redacción de `docs/STAGE3_CONTRACT.md`.

No modifica contratos vigentes (`MVP_CONTRACT.md`, `STAGE2_CONTRACT.md`, `STAGE2B_CONTRACT.md`, `CAPABILITIES.md`) ni introduce cambios de código.

---

## 1. Resumen ejecutivo de bloques propuestos para Etapa 3

| Bloque | Eje | Brechas incluidas | Prioridad |
| :--- | :--- | :--- | :--- |
| **3A — Proyección integral del conocimiento** | Coherencia entre estado canónico (Etapas 1, 2, 2B) y gemelos `.md` | `GAP-3-01`, `GAP-3-02` | P0 |
| **3B — Superficie del sistema, cobertura y rigor epistémico** | Inventario de superficie (`system_surface`), brechas de pruebas (`test_gaps`) y semántica de `verified`/`resolved` | `GAP-3-03`, `GAP-3-04`, `GAP-3-05` | P0 / P1 |
| **3C — Integridad del análisis estático** | Señalización de límites en Svelte, clasificación TS, resolución de instancias y ruido en referencias | `GAP-3-06`, `GAP-3-07`, `GAP-3-08`, `GAP-3-09` | P0 / P1 / P2 |

---

## 2. Registro detallado de brechas

### `GAP-3-01` — `twin_sync` omite entidades canónicas de Etapa 2B
- **Capacidad afectada:** Proyección documental (`twin_sync`, `docs/CAPABILITIES.md` §8).
- **Evidencia concreta:** En `visual-data-studio`, tras registrar un `failure_mode` para `src/server/index.ts::server#function` y una `logic_spec` (`verified`) más una `discrepancy` (`resolved`) para `src/server/db.ts::StudioDatabase.createTable#method`, `twin_sync(sync_all: true)` generó `index.ts.md` con `claims_count: 0` y el mensaje *"Todavía no se han registrado afirmaciones ni bloques analizados para este archivo"*, y `db.ts.md` omitió la `logic_spec` y la discrepancia.
- **Comportamiento actual:** `twin_sync` consulta únicamente la tabla `claims` de Etapa 1 y desconoce `logic_specs`, `failure_modes`, `state_machines` y `discrepancies`.
- **Comportamiento esperado:** `twin_sync` proyecta de forma unificada las afirmaciones (`claims`) y todas las entidades vigentes de Etapa 2B asociadas al archivo (`logic_specs`, `failure_modes`, `state_machines`, `discrepancies` y su resolución), manteniendo su única representación canónica.
- **Impacto sobre la investigación:** Divergencia entre el conocimiento almacenado en SQLite/`events.jsonl` y el gemelo documental `.md`, produciendo falsos negativos de documentación.
- **Prioridad:** P0 (Crítica).
- **Bloque propuesto:** `3A`.
- **Criterio verificable de aceptación:** Un archivo sin `claims` pero con al menos un `failure_mode`, `state_machine`, `logic_spec` o `discrepancy` proyecta dichas entidades en su `<archivo>.md` y nunca declara ausencia total de conocimiento analizado; `twin_sync` refleja cambios de estado (`analyzed`, `verified`, `stale`, `resolved`).

---

### `GAP-3-02` — Proyección documental sin distinción explícita de estados epistémicos
- **Capacidad afectada:** Proyección documental y trazabilidad de cobertura (`twin_sync`, `docs/CAPABILITIES.md` §7.4 y §8).
- **Evidencia concreta:** `index.ts.md` y `App.svelte.md` presentaron el mismo mensaje genérico de estado vacío pese a que `index.ts` tenía un `failure_mode` (`analyzed`) y `App.svelte` ni siquiera había podido ser analizado por AST (`block_extractor_v1` con 0 referencias).
- **Comportamiento actual:** El gemelo `.md` solo distingue binariamente `fresh`/`stale` a nivel de archivo y presencia/ausencia de `claims`.
- **Comportamiento esperado:** El contrato de proyección distingue explícitamente entre: (a) conocimiento vigente (`analyzed`/`verified`), (b) conocimiento obsoleto (`stale`), (c) investigado sin resultados, (d) no investigado y (e) no analizable por limitaciones del extractor.
- **Impacto sobre la investigación:** Impide al auditor saber si una sección vacía en un `.md` se debe a falta de investigación, imposibilidad técnica de análisis o ausencia real de hallazgos.
- **Prioridad:** P0 (Crítica).
- **Bloque propuesto:** `3A`.
- **Criterio verificable de aceptación:** Cada gemelo `.md` generado por `twin_sync` declara explícitamente el estado de cobertura del archivo y de sus unidades conforme a las categorías definidas, verificable mediante pruebas de integración sobre archivos analizados, obsoletos, vacíos y no soportados por AST.

---

### `GAP-3-03` — Ausencia de inventario estructurado de superficie del sistema (`system_surface`)
- **Capacidad afectada:** Descubrimiento panorámico y fronteras del sistema (`panoramic_scan`, `docs/CAPABILITIES.md` §6).
- **Evidencia concreta:** Sobre `visual-data-studio`, `panoramic_scan` detectó `package.json` y `tests/schema_and_db.test.ts`, pero omitió `tsconfig.json`, `vite.config.ts`, `index.html`, `studio.db` (archivo SQLite persistente), las variables de entorno `PORT` y `VDS_DB_PATH`, y los endpoints HTTP expuestos en `src/server/index.ts` (`/api/tables`, `/api/relations`, `/api/tables/:name/rows`, `/api/export-spec`).
- **Comportamiento actual:** `panoramic_scan` enumera manifiestos básicos, archivos fuente y archivos de test por nombre, sin extraer superficie operativa ni fronteras I/O.
- **Comportamiento esperado:** El motor descubre y persiste de forma determinista elementos de superficie observable (configuraciones de build/lenguaje, variables de entorno leídas, archivos de persistencia/estado, endpoints o puertos declarados y dependencias de runtime) marcando su procedencia y limitaciones de detección.
- **Impacto sobre la investigación:** El agente no obtiene un mapa de fronteras reales del sistema sin leer manualmente cada archivo de configuración y entrada.
- **Prioridad:** P0 (Alta).
- **Bloque propuesto:** `3B`.
- **Criterio verificable de aceptación:** Al ejecutar el escaneo/inventario de superficie sobre `visual-data-studio`, el motor reporta `tsconfig.json`, `vite.config.ts`, `index.html`, `studio.db`, `PORT`, `VDS_DB_PATH` y las rutas `/api/*` con archivo y línea de origen.

---

### `GAP-3-04` — Detección de archivos de prueba sin mapa de cobertura real ni brechas (`test_gaps`)
- **Capacidad afectada:** Evaluación de verificación y cobertura (`panoramic_scan` / `spec_record`, `docs/CAPABILITIES.md` §3 y §6).
- **Evidencia concreta:** `npm test` (`vitest run`) ejecutó `2 passed (2)` en `tests/schema_and_db.test.ts`, cubriendo únicamente `StudioDatabase`; tanto `src/server/index.ts` (API HTTP) como los 3 componentes `.svelte` carecían por completo de pruebas, pero el motor solo listó `test_files: ["tests/schema_and_db.test.ts"]` sin reflejar qué módulos quedan descubiertos.
- **Comportamiento actual:** El motor enumera archivos de test pero no relaciona qué módulos o símbolos están alcanzados por pruebas frente a cuáles carecen de cobertura observable.
- **Comportamiento esperado:** El motor distingue entre "existe un archivo de pruebas" y "qué unidades tienen cobertura observable", registrando explícitamente qué módulos/endpoints/componentes no tienen pruebas vinculadas (`test_gaps`) sin confundir la ausencia de enlace estático con prueba inexistente cuando haya ejecución indirecta.
- **Impacto sobre la investigación:** Riesgo de sobreestimar la verificación de un proyecto porque una suite parcial pasa en verde.
- **Prioridad:** P0 (Alta).
- **Bloque propuesto:** `3B`.
- **Criterio verificable de aceptación:** Sobre `visual-data-studio`, la capacidad de brechas de pruebas identifica que `tests/schema_and_db.test.ts` referencia `src/server/db.ts` (`StudioDatabase`) y señala explícitamente a `src/server/index.ts` y `src/ui/*.svelte` como módulos sin cobertura de pruebas observable.

---

### `GAP-3-05` — Ambigüedad epistémica entre `discrepancy: resolved` y corrección en código, y entre suite verde y `verified_aspects`
- **Capacidad afectada:** Modelo epistémico de `spec_record` y `resolve_discrepancy` (`docs/STAGE2B_CONTRACT.md`, `docs/CAPABILITIES.md` §1 y §6).
- **Evidencia concreta:** En `visual-data-studio` se marcó como `resolved` la discrepancia de `createTable` (`CREATE TABLE IF NOT EXISTS` vs `INSERT OR REPLACE`) porque se confirmó su existencia en el diseño MVP, aunque el código sigue teniendo esa conducta. Asimismo, una `logic_spec` se marcó como `verified` (`verified_aspects: ["then"]`) citando `"vitest (2/2 passed)"` en texto libre sin estructurar qué caso de prueba concreto verifica cada aspecto.
- **Comportamiento actual:** `resolve_discrepancy` solo distingue `resolved | dismissed` sin explicitar si la resolución fue *interpretativa/documentada* frente a *corregida en código*; y `verification_basis` es una cadena libre que no vincula la prueba específica con el aspecto verificado.
- **Comportamiento esperado:** Distinguir explícitamente la naturaleza de la resolución de una discrepancia (ej. `code_fixed` vs `acknowledged_limitation` / `false_positive` / `design_clarified`) y exigir trazabilidad concreta del caso de prueba o traza que sustenta un aspecto `verified`.
- **Impacto sobre la investigación:** Evita confundir una discrepancia explicada con un defecto corregido, o una suite global verde con la verificación de un invariante puntual.
- **Prioridad:** P1 (Media-Alta).
- **Bloque propuesto:** `3B` (con impacto en contratos de Etapa 2B).
- **Criterio verificable de aceptación:** `resolve_discrepancy` y `spec_record` permiten consultar y proyectar sin ambigüedad si una discrepancia sigue presente en el código y qué prueba específica respalda cada `verified_aspect`.

---

### `GAP-3-06` — Silencio ante limitaciones de análisis en archivos `.svelte` (`refs: 0`, `unresolved: 0`)
- **Capacidad afectada:** Transparencia de cobertura y zonas ciegas (`inspect_blocks`, `expand_context`, `docs/CAPABILITIES.md` §7.1).
- **Evidencia concreta:** `App.svelte`, `SheetGrid.svelte` y `RelationCanvas.svelte` fueron procesados por `block_extractor_v1`, devolviendo `refs: 0`, `unresolved: 0` y `warnings: []`, a pesar de que sus bloques `<script lang="ts">` contienen imports hacia `../shared/schema` y llamadas `fetch('/api/...')`.
- **Comportamiento actual:** Cuando un archivo cae en un extractor heurístico sin soporte de referencias, reporta listas vacías sin declarar que no pudo extraer referencias.
- **Comportamiento esperado:** Todo resultado de extracción declara explícitamente el estado de análisis de referencias (`analyzed_ok`, `not_supported_for_references`, `partial_with_unresolved`, `none_found`) y emite un aviso/ítem `unresolved` cuando un lenguaje o bloque (como `.svelte`) no posee analizador de referencias.
- **Impacto sobre la investigación:** Peligro epistemológico directo: el agente o auditor interpreta `refs: 0` como "componente aislado sin dependencias" cuando en realidad hubo ceguera del analizador.
- **Prioridad:** P0 (Crítica).
- **Bloque propuesto:** `3C`.
- **Criterio verificable de aceptación:** `inspect_blocks` y `expand_context` sobre `App.svelte` declaran explícitamente en su salida (`coverage` / `unresolved_items` / `warnings`) que el extractor no soporta extracción de referencias en `.svelte`, diferenciándolo de un archivo `.ts` sin referencias reales.

---

### `GAP-3-07` — Clasificación errónea de constantes TypeScript inicializadas con llamadas como `#function`
- **Capacidad afectada:** Adaptador AST TypeScript (`treesitter_ts_v1`, `src/ast.rs`).
- **Evidencia concreta:** En `visual-data-studio`, `inspect_blocks` identificó `src/server/index.ts::PORT#function` (`const PORT = Number(...)`), `src/server/index.ts::server#function` (`const server = http.createServer(...)`) y `src/ui/main.ts::app#function` (`const app = mount(...)`).
- **Comportamiento actual:** La regla de extracción de declaraciones léxicas en TypeScript asigna `kind = "function"` a variables cuyo inicializador contiene o es una expresión de invocación sin verificar si se trata de `arrow_function` o `function_expression`.
- **Comportamiento esperado:** Solo `function_declaration`, `method_definition`, `arrow_function` y `function_expression` se clasifican como `function`/`method`; las constantes de valor (`const PORT = Number(...)`) no se etiquetan como `#function`.
- **Impacto sobre la investigación:** Contamina las identidades estructurales (`symbol_identity`) y distorsiona el conteo de funciones del módulo.
- **Prioridad:** P1 (Media-Alta).
- **Bloque propuesto:** `3C`.
- **Criterio verificable de aceptación:** En `src/server/index.ts` y `src/ui/main.ts`, `PORT`, `server` y `app` dejan de clasificarse como `#function`, mientras `sendJson`, `readBody` y funciones flecha reales conservan su identidad `#function`.

---

### `GAP-3-08` — `expand_context` en TS no enlaza instanciación de clases ni llamadas sobre instancias
- **Capacidad afectada:** Resolución inter-archivo y grafo AST (`expand_context`, `src/engine.rs` / `src/ast.rs`).
- **Evidencia concreta:** `src/server/index.ts` importa `{ StudioDatabase } from './db.ts'`, crea `const db = new StudioDatabase(...)` e invoca 7 métodos (`db.listTables()`, `db.createTable()`, etc.). Sin embargo, `expand_context` sobre `src/server/db.ts::StudioDatabase#class` devolvió `nodes_count: 1, rels_count: 0`.
- **Comportamiento actual:** El resolvedor TS conecta importaciones nominales de funciones y namespaces (`ns.fn()`), pero no resuelve `new ImportedClass(...)` ni el tipo local `const db = new StudioDatabase(...)` para enlazar `db.createTable()` con `StudioDatabase.createTable#method`.
- **Comportamiento esperado:** Resolver instanciaciones `new ClassName()` hacia `ClassName#class` / `ClassName.constructor#method` y propagar el enlace local básico (`const v = new ClassName()`) para conectar `v.method()` con `ClassName.method#method` (o marcar como `unresolved` explícito si es polimórfico/dinámico).
- **Impacto sobre la investigación:** Rompe el grafo de dependencias entre la capa HTTP y la capa de persistencia en código orientado a clases/servicios.
- **Prioridad:** P1 (Media-Alta).
- **Bloque propuesto:** `3C`.
- **Criterio verificable de aceptación:** `expand_context` sobre `src/server/db.ts::StudioDatabase#class` o `StudioDatabase.createTable#method` en `visual-data-studio` descubre la relación entrante desde `src/server/index.ts`.

---

### `GAP-3-09` — Ruido de expresiones encadenadas y biblioteca estándar en `static_references`
- **Capacidad afectada:** Legibilidad y densidad de señal del grafo (`extract_file_blocks`, `expand_context`).
- **Evidencia concreta:** `expand_context` sobre `src/server/index.ts` devolvió `33` nodos y `38` relaciones, incluyendo cadenas multilínea completas como `Buffer.concat(chunks).toString('utf8').trim` y primitivas (`console.log`, `Number`) sin conectar el colaborador principal (`StudioDatabase`).
- **Comportamiento actual:** El extractor captura expresiones `call_expression` completas en el texto crudo de `callee`, generando nodos largos y ruido de stdlib.
- **Comportamiento esperado:** Normalizar/acotar el identificador de referencia estática en cadenas de llamadas y distinguir o filtrar llamadas a primitivas/builtins frente a símbolos del proyecto o dependencias externas relevantes.
- **Impacto sobre la investigación:** Satura la ventana de contexto del agente con nodos poco informativos durante `expand_context`.
- **Prioridad:** P2 (Media).
- **Bloque propuesto:** `3C`.
- **Criterio verificable de aceptación:** Las referencias extraídas en `src/server/index.ts` y `src/server/db.ts` no emiten cadenas multilínea crudas como destino de grafo y priorizan símbolos/módulos del proyecto.

---

## 3. Exclusiones explícitas fuera de Etapa 3
De acuerdo con la evidencia de campo, **no** se incluyen en Etapa 3 (quedan diferidas):
- `language_rationale` avanzado (§5 de `CAPABILITIES.md`).
- Taxonomías extensas de `patterns`, `industry_alternatives` y arqueología Git profunda (§3 y §4 de `CAPABILITIES.md`).
- Adaptador Tree-sitter completo para `.svelte` (en 3C basta señalización explícita de limitación; un parser completo se evaluará solo si la carga de proyectos Svelte lo justifica).
- Endurecimiento operativo independiente (`USER` no-root en `Dockerfile`, job Docker en CI, optimizaciones SQLite N+1), que se gestiona en pista operativa separada del contrato funcional de Etapa 3.
