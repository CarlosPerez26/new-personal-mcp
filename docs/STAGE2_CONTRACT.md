# `new-personal-mcp` — Contrato Técnico de la Etapa 2

Este documento define el contrato técnico para evolucionar `new-personal-mcp` desde el prototipo MVP de la Etapa 1 ([docs/MVP_CONTRACT.md](MVP_CONTRACT.md)) hacia extracción sintáctica real mediante **Tree-sitter** y **navegación contextual del grafo**, conservando intactas las garantías de procedencia, seguridad de rutas y vigencia de [docs/CAPABILITIES.md](CAPABILITIES.md).

---

## 1. Prioridad de lenguajes y principio rector

La Etapa 2 prioriza tres ecosistemas concretos con cobertura explícita de extensiones:
1. **TypeScript / JavaScript:** `.ts`, `.tsx`, `.mts`, `.cts`, `.js`, `.jsx`, `.mjs`, `.cjs`.
2. **Rust:** `.rs`.
3. **Go:** `.go`.

*(Svelte `.svelte` y Python `.py` conservan soporte experimental mediante `block_extractor_v1` como respaldo mientras se incorporan sus adaptadores específicos).*

**Regla invariante:** ningún adaptador AST decide el significado de negocio ni asigna estado `verified`. El motor extrae estructura y referencias estáticas (`evidence_collected` / `static_reference`); el agente interpreta responsabilidades, invariantes y contratos (`analyzed` / `verified`).

---

## 2. Contrato funcional de `AstAdapter`

`block_extractor_v1` se conserva como respaldo explícito (`fallback`). Todo adaptador `tree-sitter` implementa una interfaz común con seis responsabilidades obligatorias:

| Operación | Responsabilidad |
| :--- | :--- |
| **`metadata()`** | Declara `analyzer_id` (ej. `treesitter_ts_v1`), lenguaje, lista completa de extensiones soportadas, versión de gramática, `supported_nodes`, `resolvable_refs` y `known_limitations`. |
| **`supports(path)`** | Determina de forma determinista si el adaptador acepta analizar el archivo según su extensión o cabecera. |
| **`parse(content, path)`** | Construye el árbol sintáctico Tree-sitter sobre UTF-8 validado y reporta nodos `ERROR`/`MISSING` sin abortar el análisis parcial. |
| **`extract_units(tree, content, path, file_sha256)`** | Extrae las unidades sintácticas normalizadas conservando jerarquías y rangos exactos. |
| **`extract_references(tree, content, units)`** | Detecta referencias estáticas candidatas (`calls`, `imports`, `implements`, `uses_type`) distinguiendo detección de resolución. |
| **`report_coverage(tree, units, refs)`** | Emite métricas de cobertura real, limitaciones y elementos clasificados en `unresolved`. |

### Formato normalizado de unidades extraídas
Cada unidad producida por `extract_units()` incluye:
* `symbol`: nombre legible de la unidad (ej. `StudioDatabase.createTable`).
* `symbol_identity`: identificador estructural estable (ej. `src/server/db.ts::StudioDatabase::createTable#method`), diseñado para no depender exclusivamente de un rango de líneas ni colisionar ante homónimos.
* `kind`: categoría normalizada (`function`, `method`, `class`, `struct`, `interface`, `trait`, `impl`, `enum`, `type_alias`, `test_case`, `module_bootstrap`).
* `node_type`: tipo exacto del nodo en la gramática Tree-sitter (ej. `function_declaration`, `function_item`, `method_declaration`).
* `parent_symbol`: unidad contenedora inmediata cuando existe anidamiento (ej. `StudioDatabase` o `describe` suite).
* `visibility` y `signature`: visibilidad (`pub`, `pub(crate)`, `export`, `private`, etc.) y cabecera textual.
* `line_start`, `line_end` **y** `byte_start`, `byte_end`: delimitación tanto en líneas (legible para humanos) como en bytes exactos (inequívoca para fragmentos originales).
* `block_sha256`, `file_sha256` y `analyzer_id`: trazabilidad completa de la extracción.

### Identidad de símbolos entre versiones
La identidad estructural (`symbol_identity`) sienta las bases para distinguir entre una unidad modificada, renombrada, trasladada de archivo o reemplazada entre distintos commits, sin depender únicamente de `nombre + L_inicio..L_fin`.

---

## 3. Niveles de resolución de referencias y taxonomía de `unresolved`

### Niveles de resolución de referencias
Toda referencia registrada separa su **origen epistemológico** (`static_reference`, `runtime_observed`, `semantic_inference`) de su **estado de resolución (`resolution_status`)**:
1. **`detected`:** el parser observó una llamada o identificador (ej. `database.create_table()`), pero aún no vincula su destino a una declaración concreta.
2. **`resolved_static`:** el adaptador o motor pudo vincular la referencia estáticamente a una declaración conocida (`target_identity`).
3. **`runtime_observed`:** existe evidencia de ejecución real que confirma el enlace.

### Taxonomía explícita de `unresolved` y limitaciones
Para evitar que las limitaciones del extractor parezcan defectos del proyecto analizado, todo elemento no resuelto debe clasificarse en una de estas cinco categorías:
* **`syntax_error`:** error sintáctico real presente en el código fuente (`ERROR`/`MISSING` en AST).
* **`parser_unparsed`:** fragmento que el parser no pudo interpretar pese a la gramática.
* **`unsupported_construct`:** construcción válida del lenguaje que el adaptador actual todavía no sabe extraer.
* **`unresolved_reference`:** referencia detectada cuyo destino no pudo resolverse estáticamente.
* **`external_context_required`:** construcción cuya resolución depende de información externa (expansión de macros, reflexión, despacho dinámico o código generado).

---

## 4. Navegación contextual del grafo (`expand_context`)

Para recorrer progresivamente el sistema sin cargar todo el repositorio en la ventana de contexto del agente, se incorporará la herramienta MCP **`expand_context`**:

* **Entradas y límites explícitos:**
  * `repo_path` (obligatorio, validado mediante `resolve_safe_read_path`).
  * `target` (`claim_id`, `symbol_identity`, `file_path`, o búsqueda textual por `symbol`).
  * `direction`: `"outgoing"` | `"incoming"` | `"both"` (por defecto `"both"`; valores inválidos se rechazan).
  * `depth`: acotado a `1..2` (por defecto `1`).
  * `max_nodes`: límite de nodos devueltos (`1..=500`, por defecto `50`).
  * `max_relations`: límite de aristas devueltas (`1..=1000`, por defecto `100`).
  * `max_scan_files`: límite estricto de archivos fuente indexados para resolución AST inter-archivo (`1..=500`, por defecto `200`; nunca se supera, solo consume presupuesto con extensiones AST e informa `ast_files_scanned`, `ast_files_omitted` y `ast_scan_truncated`).
  * `epistemic_filter` (opcional) y `include_stale` (bool, por defecto `true` marcando explícitamente su estado).
* **Reglas de resolución, ciclos y orden:**
  * **Desambiguación explícita e inter-archivo:** si un `target` textual coincide con múltiples símbolos (`symbol_identity`), la herramienta no elige uno en silencio: devuelve la lista de candidatos para que el agente seleccione el exacto. En resolución estática inter-archivo, no basta la unicidad nominal global: exige exactamente 1 candidato único **y** evidencia estructural (`use` en Rust; bindings de `import`, visibilidad `export`/`export_default`, `export { ... }` local y reexportaciones en TS/JS donde `export *` nunca propaga `default`; o `package_clause` + directorio/alias en Go, limitación conocida: sin resolución completa de rutas `go.mod`, por lo que subárboles homónimos permanecen en `detected`).
  * **Puente `from_ref`/`to_ref` y `target_identity`:** normaliza referencias textuales existentes en `relations` hacia `symbol_identity`, `evidence` y `claims` vinculados, y conecta las referencias AST resueltas mediante `target_identity` para navegación `outgoing` e `incoming` entre archivos.
  * **Control de ciclos y duplicados:** mantiene un conjunto `visited` para evitar bucles infinitos y deduplica aristas por `(from_ref, to_ref, semantic_type, epistemic_origin)`.
  * **Orden determinista y truncamiento:** ordena por distancia (`depth`), luego por prioridad semántica/epistémica y orden léxico; si se alcanza `max_nodes` o `max_relations`, devuelve `truncated: true` y lista las ramas/referencias `unresolved`.
  * **Tratamiento de `stale`:** la vigencia se evalúa por bloque usando `symbol_identity` persistido (o coincidencia única de `symbol` / rango de líneas cuando no hay identidad AST), conservando vigencia ante cambios externos al bloque e invalidando ante reemplazos de identidad (`User.save` → `Admin.save`); las aristas `stale` se etiquetan con `"stale": true` (y se excluyen si `include_stale: false`).

---

## 5. Línea base obligatoria y metodología de evaluación

Antes de implementar `tree-sitter` en [src/blocks.rs](../src/blocks.rs), se ejecutará una **prueba externa de referencia** sobre **tres repositorios open-source reales** (TypeScript, Rust y Go) usando `block_extractor_v1`.

### Metodología reproducible
1. **Fijar versión exacta:** registrar el hash de commit (`HEAD`) de cada repositorio de referencia.
2. **Conservar resultados originales:** guardar los reportes JSON íntegros generados por `block_extractor_v1` como línea base.
3. **Casos de control conocidos:** seleccionar por repositorio una muestra verificada de unidades (extracción correcta, delimitación incorrecta y unidad omitida).
4. **Métricas comparativas:** evaluar precisión de delimitación (`line_start..line_end`), cobertura de unidades por tipo, falsos positivos y tasa/categoría de `unresolved`.
5. **Rendimiento:** registrar tiempo de ejecución y volumen procesado bajo `max_files`/`offset`.
6. **Repetición controlada:** volver a correr exactamente los mismos commits con cada adaptador `tree-sitter` para demostrar la mejora frente a la línea base.

---

## 6. Evolución progresiva de conocimiento avanzado (Etapa 2B)

Una vez validados los adaptadores AST y `expand_context`, se incorporarán de forma incremental:
1. **Resolución formal de `discrepancies`:** flujo para resolver `contradiction`, `ambiguity` y `dead_code` conservando justificación y evidencia resolutiva en `events.jsonl`.
2. **Consultas de `state_machines`, `failure_modes` y `logic_specs` (*Given / When / Then*):** almacenadas como entidades canónicas vinculadas a sus bloques y cubiertas por detección de deriva `sha256`.

---

## 7. Criterios de aceptación de la Etapa 2

1. **Línea base documentada** sobre 3 repositorios open-source reales (TypeScript, Rust y Go) con commits fijados.
2. **Adaptadores `tree-sitter`** para TypeScript/JS, Rust y Go cumpliendo el contrato `AstAdapter`, con mejora demostrada frente a la línea base de `block_extractor_v1`.
3. **Herramienta `expand_context`** operativa en `stdio`, `Streamable HTTP` y `cli --json`, con límites explícitos, prevención de ciclos y confinamiento de rutas.
4. **Cero regresiones** sobre la suite de pruebas de Etapa 1 congelada al iniciar la línea base (10 pruebas de integración en `tests/mvp_flow.rs` y workflow de CI en GitHub Actions).
