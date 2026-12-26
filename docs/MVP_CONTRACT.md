# `new-personal-mcp` — Contrato MVP (Etapa 1)

Este documento congela el alcance mínimo viable del motor `new-personal-mcp` para validar:
1. Caminos claros y guiados para el agente (`next_steps` explícitos en cada respuesta).
2. Motor único reutilizable con adaptación declarativa por proyecto (`in_repo` o `external`) y confinamiento estricto de rutas dentro del repositorio.
3. Continuidad entre sesiones mediante persistencia dual (`events.jsonl` portable + SQLite reconstruible).

---

## 1. Modos de ejecución sobre un único motor

Un mismo núcleo de despacho (`engine::dispatch_tool`) atiende todas las herramientas y se expone por tres interfaces:

| Modo | Uso principal | Transporte / Formato |
| :--- | :--- | :--- |
| **`stdio`** | Clientes MCP locales (Antigravity IDE, `docker run -i`) | JSON-RPC 2.0 sobre `stdin`/`stdout` |
| **`http`** | Contenedor persistente / entorno remoto (`Streamable HTTP`) | JSON-RPC 2.0 sobre HTTP (`POST /mcp` con sesiones `Mcp-Session-Id`, negociación `Accept: text/event-stream` / `application/json`, `DELETE /mcp`, `405` en `GET /mcp`, `GET /health`) |
| **`cli --json`** | Uso y pruebas rápidas desde sandbox sin registro MCP nativo | Subcomando CLI (`new-personal-mcp call <tool> '<json>'`) con salida JSON estructurada |

Todas las respuestas de herramientas siguen un sobre uniforme:
```json
{
  "ok": true,
  "tool": "inspect_blocks",
  "project_id": "visual-data-studio",
  "git_ref": "9d21f49",
  "data": {},
  "next_steps": [
    {
      "tool": "record_claim",
      "reason": "Registrar evidencia directa y ficha block_spec de la unidad detectada",
      "suggested_args": {}
    }
  ],
  "warnings": []
}
```

---

## 2. Almacenamiento por proyecto, seguridad de rutas y continuidad en Git

El código del motor nunca guarda datos de proyectos analizados. Cada proyecto objetivo define su propio aislamiento:

* **Modos de almacenamiento (`storage_mode`):**
  * **`in_repo` (proyectos propios):** guarda en `<repo>/.personal-mcp/` y los gemelos `<archivo>.md` junto al código.
  * **`external` (repositorios de terceros):** guarda perfil, log y gemelos fuera del árbol de trabajo (ruta externa configurable), o añade exclusiones locales en `.git/info/exclude` sin ensuciar el repo.
* **Confinamiento estricto de rutas:** todas las lecturas y escrituras (`inspect_blocks`, `record_claim`, `twin_sync`) rechazan rutas absolutas, recorridos `..` y enlaces simbólicos que escapen de la raíz autorizada.
* **Persistencia dual (`events.jsonl` + SQLite):**
  * `events.jsonl`: bitácora *append-only* en texto plano, versionable en Git y sin conflictos binarios.
  * `knowledge.db` (SQLite con `WAL`): índice local rápido para consultas y proyección del estado vigente. **Se ignora en Git** (`.gitignore` o `.git/info/exclude`).
  * **Autoreconstrucción por hash:** la tabla `sync_meta` conserva el `events_sha256` de `events.jsonl`. Si `knowledge.db` no existe o el hash de `events.jsonl` cambió (incluso manteniendo el mismo número de líneas), el motor regenera el índice automáticamente.

---

## 3. Esquema en SQLite (Proyección de `events.jsonl`)

1. **`sessions`**: continuidad entre chats (`id`, `mode` [`panoramic` | `targeted`], `goal`, `success_criteria`, `git_ref`, `status` [`active` | `paused` | `completed`], `next_steps_json`, `created_at`, `updated_at`).
2. **`evidence`**: observaciones directas (`id`, `file_path`, `symbol`, `line_start`, `line_end`, `git_ref`, `file_sha256`, `block_sha256`, `analyzer`, `summary`, `raw_json`, `created_at`).
3. **`claims`**: afirmaciones canónicas únicas (`id`, `dimension`, `statement`, `epistemic_kind` [`direct_evidence` | `architectural_inference`], `status` [`evidence_collected` | `analyzed` | `hypothesis_pending` | `verified` | `stale` | `invalidated`], `confidence`, `git_ref`, `updated_at`, `block_spec_json`).
4. **`claim_evidence`**: relación N:M (`claim_id`, `evidence_id`) para evitar duplicar afirmaciones cuando existen múltiples evidencias.
5. **`relations`**: enlaces con doble eje (`id`, `from_ref`, `to_ref`, `epistemic_origin` [`static_reference` | `runtime_observed` | `semantic_inference`], `semantic_type`, `evidence_id`, `git_ref`).
6. **`discrepancies`**: contradicciones, ambigüedades y código muerto sin desambiguar en silencio (`id`, `kind` [`contradiction` | `ambiguity` | `dead_code`], `claim_a_id`, `claim_b_id`, `description`, `status` [`open` | `resolved`], `resolution_note`, `updated_at`).
7. **`twin_projections`**: control de deriva de gemelos `.md` (`source_path`, `twin_path`, `git_ref`, `file_sha256`, `units_json`, `validity` [`fresh` | `stale`], `synced_at`).
8. **`history_events`**: espejo indexado de `events.jsonl` (`seq`, `event_id`, `session_id`, `entity_type`, `entity_id`, `action`, `payload_json`, `git_ref`, `ts`).
9. **`sync_meta`**: metadatos de sincronización (`key`, `value`, incluyendo `events_sha256`).

---

## 4. Catálogo de las 6 herramientas MCP (Flujo guiado)

### 1. `profile_init`
* **Propósito:** inicializar o cargar el perfil declarativo del proyecto (`.personal-mcp/profile.json`), inferir `project_id` desde manifiestos (`package.json`, `Cargo.toml`) o parámetro explícito, y configurar exclusiones por defecto (`dist`, `build`, `node_modules`, `target`, lockfiles).
* **Siguiente paso sugerido:** `context_resume` (si ya existen eventos previos) o `panoramic_scan` (si es un proyecto nuevo).

### 2. `context_resume`
* **Propósito:** punto de entrada al abrir una nueva conversación. Reconstruye `knowledge.db` desde `events.jsonl` si hace falta, compara los `sha256` actuales de archivos con lo registrado, marca como `stale` los `claims` y `twin_projections` afectados y resume el estado vigente.

### 3. `panoramic_scan`
* **Propósito:** reconocimiento determinista inicial del repositorio sin inventar semántica. Lista archivos relevantes, manifiestos, puntos de entrada, suite de pruebas, zonas omitidas/ciegas (`unresolved`) y su `sha256`.
* **Siguiente paso sugerido:** `inspect_blocks` sobre el primer punto de entrada o archivo prioritario.

### 4. `inspect_blocks`
* **Propósito:** extractor determinista (`block_extractor_v1`, puente hacia adaptadores AST/`tree-sitter` en Etapa 2) que identifica unidades sintácticas y lógicas dentro de un archivo o de todo el proyecto (funciones, métodos, clases, bloques Svelte `<script>`/`template`/`<style>`, casos de prueba `test_case` y módulos `module_bootstrap`), omitiendo archivos de configuración del framework en modo lote y devolviendo líneas exactas y `block_sha256`.
* **Siguiente paso sugerido:** `record_claim` con ficha `block_spec` sobre el bloque detectado.

### 5. `record_claim`
* **Propósito:** registrar de forma atómica evidencia directa, afirmación canónica, ficha técnica estructurada (`block_spec`: `responsibility`, `inputs`, `outputs`, `logic_and_invariants`, `execution_model`, `side_effects`, `failure_recovery`, `audit_notes`), relaciones con doble eje y discrepancias.
* **Siguiente paso sugerido:** `twin_sync` sobre el archivo documentado.

### 6. `twin_sync`
* **Propósito:** generar o auditar `<archivo>.md` (o todos los archivos fuente con `sync_all: true`) en **prosa continua y párrafos**, separando comprensión objetiva, dependencias y señales de auditoría. Antes de proyectar, verifica deriva contra los hashes reales para que ningún gemelo respaldado por código modificado quede marcado como `fresh`.

---

## 5. Criterio de éxito de la Etapa 1 (Prototipo)
1. El binario Rust compila con `cargo build` y pasa tests de integración (flujo completo, seguridad de rutas, deriva `stale`, reconstrucción desde `events.jsonl`, extracción de bloques y sesiones HTTP/SSE).
2. `Dockerfile` construye una imagen ejecutable en `stdio`, `http` y `cli --json`.
3. Validado de extremo a extremo sobre un segundo repositorio real (`CarlosPerez26/visual-data-studio`).

---

## 6. Regla de alcance (`ScopePolicy`) en modo lote vs acceso puntual (M3)
* **Escaneos en lote** (`panoramic_scan`, `expand_context`, `inspect_blocks` sin `file_path`, `twin_sync(sync_all=true)`, `dependency_inventory`): aplican `ScopePolicy` (`ALWAYS_EXCLUDED_DIRS` + `exclude_globs`).
* **Acceso puntual con ruta explícita** (`inspect_blocks(file_path)`, `record_claim`, `spec_record`, `twin_sync(target_file)`): exigen confinamiento estricto dentro de `repo_root` (`resolve_safe_read_path` / `resolve_safe_write_path`), permitiendo deliberadamente inspeccionar bajo demanda un archivo excluido del barrido general.
