# `new-personal-mcp` — Contrato Técnico de la Etapa 2

Este documento define el contrato técnico para evolucionar `new-personal-mcp` desde el prototipo MVP de la Etapa 1 ([docs/MVP_CONTRACT.md](MVP_CONTRACT.md)) hacia extracción sintáctica real mediante **Tree-sitter** y **navegación contextual del grafo**, conservando intactas las garantías de procedencia, seguridad de rutas y vigencia de [docs/CAPABILITIES.md](CAPABILITIES.md).

---

## 1. Prioridad de lenguajes y principio rector

La Etapa 2 prioriza los tres ecosistemas más frecuentes en repositorios modernos e infraestructura de IA:
1. **TypeScript / TSX / JavaScript / JSX**
2. **Rust**
3. **Go**

*(Svelte y Python conservan soporte mediante `block_extractor_v1` mientras se incorporan sus adaptadores específicos).*

**Regla invariante:** ningún adaptador AST decide el significado de negocio ni asigna estado `verified`. El motor extrae estructura y referencias estáticas (`evidence_collected` / `static_reference`); el agente interpreta responsabilidades, invariantes y contratos (`analyzed` / `verified`).

---

## 2. Línea base obligatoria antes de implementar Tree-sitter

Antes de sustituir `block_extractor_v1` en [src/blocks.rs](../src/blocks.rs), se ejecutará una **prueba externa de referencia** sobre tres repositorios open-source reales (uno en TypeScript, uno en Rust y uno en Go) usando el motor actual.

Para cada repositorio se registrará como línea base:
* Archivos candidatos inspeccionados, omitidos y paginación (`max_files` / `offset`).
* Total de bloques extraídos por tipo (`function`, `method`, `struct`/`class`, `interface`/`trait`, `test_case`, `module_bootstrap`).
* Casos fallidos o delimitados incorrectamente (cadenas multilínea, macros, firmas complejas, métodos anidados).
* Elementos declarados en `unresolved`.

El paso a `tree-sitter` solo se considerará exitoso cuando demuestre mejoras medibles frente a esta línea base sin degradar velocidad ni estabilidad.

---

## 3. Contrato de Adaptadores AST (`AstAdapter`)

`block_extractor_v1` se conserva como respaldo explícito (`fallback`). Cada adaptador `tree-sitter` por lenguaje debe implementar una interfaz común y declarar obligatoriamente su perfil de capacidades:

```text
AstAdapterMetadata:
  - analyzer_id:        ej. "treesitter_ts_v1" | "treesitter_rust_v1" | "treesitter_go_v1"
  - extensions:         ej. [".ts", ".tsx", ".mts"]
  - grammar_version:    versión exacta del crate tree-sitter-<lang>
  - supported_nodes:    tipos de unidades que extrae (function, method, struct, class, interface, trait, impl, enum, type_alias, test_case)
  - resolvable_refs:    qué enlaces estáticos detecta (imports, llamadas directas, tipos en firma, implementaciones)
  - known_limitations:  qué queda fuera de alcance (macros proc/declarativas, reflexión, despacho dinámico, código generado)
```

### Salida normalizada por archivo
Cada ejecución del adaptador produce:
1. **Unidades extraídas:** `symbol`, `kind`, `parent_symbol` (ej. `StudioDatabase` para `StudioDatabase.createTable`), `visibility`, `signature`, `line_start`, `line_end`, `block_sha256`.
2. **Referencias estáticas candidatas (`static_relations`):** enlaces `from_ref` → `to_ref` con `epistemic_origin: "static_reference"` y `semantic_type` (`calls`, `imports`, `implements`, `uses_type`), nunca promovidos a `runtime_observed`.
3. **Zonas ciegas y errores (`unresolved`):** nodos `ERROR`/`MISSING` del árbol sintáctico, macros no expandidas o invocaciones dinámicas no resueltas.
4. **Métricas de cobertura real:** `parsed_ok` (bool), `syntax_error_nodes` (usize), `blocks_extracted` (usize), `fallback_used` (bool).

---

## 4. Navegación contextual del grafo (`expand_context`)

Para que las relaciones almacenadas en SQLite (`relations`) y las detectadas por los adaptadores AST sean navegables bajo demanda sin cargar todo el repositorio en el contexto del agente, se añadirá la herramienta MCP **`expand_context`**:

* **Entradas:**
  * `repo_path` (obligatorio, sujeto a `resolve_safe_read_path`).
  * `target` (`symbol`, `file_path` o `claim_id`).
  * `direction`: `"outgoing"` (dependencias/callees), `"incoming"` (invocadores/callers) o `"both"` (por defecto).
  * `depth`: entero acotado (`1` o `2`, por defecto `1`) para proteger la ventana de contexto.
  * `epistemic_filter` (opcional): filtrar por `static_reference`, `runtime_observed` o `semantic_inference`.
* **Salidas:**
  * Nodo objetivo con sus afirmaciones canónicas vigentes y estado (`verified`, `stale`, etc.).
  * Vecindad estructurada: dependencias salientes, invocadores entrantes, pruebas asociadas y configuraciones vinculadas.
  * Lista explícita de referencias `unresolved` o ramas truncadas por límite de `depth`, más `next_steps` accionables.

---

## 5. Evolución progresiva de conocimiento avanzado (Etapa 2B)

Una vez validados los adaptadores AST y `expand_context`, se incorporarán de forma incremental:
1. **Resolución formal de `discrepancies`:** herramienta o acción para cerrar `contradiction`, `ambiguity` y `dead_code` conservando justificación y evidencia resolutiva en `events.jsonl`.
2. **Consultas de `state_machines`, `failure_modes` y `logic_specs` (*Given / When / Then*):** almacenadas como entidades canónicas vinculadas a sus bloques y cubiertas por detección de deriva `sha256`.

---

## 6. Criterios de aceptación de la Etapa 2

1. **Línea base documentada** sobre 3 repositorios open-source reales (TypeScript, Rust y Go).
2. **Adaptadores `tree-sitter`** para TypeScript/TSX, Rust y Go declarando metadatos, cobertura y `unresolved`, con comparación medible frente a `block_extractor_v1`.
3. **Herramienta `expand_context`** operativa por `stdio`, `Streamable HTTP` y `cli --json`, con pruebas de integración y confinamiento de rutas.
4. **Cero regresiones** en los 10 tests de Etapa 1 ni en el workflow de CI en GitHub Actions.
