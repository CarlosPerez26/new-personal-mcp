# `new-personal-mcp` — Contrato MVP (Etapa 1)

Este documento congela el alcance mínimo viable del motor `new-personal-mcp` para validar:
1. Caminos claros y guiados para el agente (`next_steps` explícitos en cada respuesta).
2. Motor único reutilizable con adaptación declarativa por proyecto (`in_repo` o `external`).
3. Continuidad entre sesiones mediante persistencia dual (`events.jsonl` portable + SQLite reconstruible).

---

## 1. Modos de ejecución sobre un único motor

Un mismo núcleo de despacho (`core::dispatch`) atiende todas las herramientas y se expone por tres interfaces:

| Modo | Uso principal | Transporte / Formato |
| :--- | :--- | :--- |
| **`stdio`** | Clientes MCP locales (Antigravity IDE, `docker run -i`) | JSON-RPC 2.0 sobre `stdin`/`stdout` |
| **`http`** | Contenedor persistente / entorno remoto (`Streamable HTTP`) | JSON-RPC 2.0 sobre HTTP (`POST /mcp`, puerto configurable) |
| **`cli --json`** | Uso y pruebas rápidas desde sandbox sin registro MCP nativo | Subcomando CLI (`new-personal-mcp call <tool> '<json>'`) con salida JSON estructurada |

Todas las respuestas de herramientas siguen un sobre uniforme:
```json
{
  "ok": true,
  "tool": "panoramic_scan",
  "project_id": "ejemplo-app",
  "git_ref": "a1b2c3d",
  "data": {},
  "next_steps": [
    {
      "tool": "record_claim",
      "reason": "Registrar evidencia inicial de puntos de entrada detectados",
      "suggested_args": {}
    }
  ],
  "warnings": []
}
```

---

## 2. Almacenamiento por proyecto y continuidad en Git

El código del motor nunca guarda datos de proyectos analizados. Cada proyecto objetivo define su propio aislamiento:

* **Modos de almacenamiento (`storage_mode`):**
  * **`in_repo` (proyectos propios):** guarda en `<repo>/.personal-mcp/` y los gemelos `<archivo>.md` junto al código.
  * **`external` (repositorios de terceros):** guarda perfil, log y gemelos fuera del árbol de trabajo (ruta externa configurable), o añade exclusiones locales en `.git/info/exclude` sin ensuciar el repo.
* **Persistencia dual (`events.jsonl` + SQLite):**
  * `events.jsonl`: bitácora *append-only* en texto plano, versionable en Git y sin conflictos binarios.
  * `knowledge.db` (SQLite con `WAL`): índice local rápido para consultas y proyección del estado vigente. **Se ignora en Git** (`.gitignore` o `.git/info/exclude`).
  * **Autoreconstrucción:** si `knowledge.db` no existe o está desactualizado respecto a `events.jsonl`, el motor reproduce los eventos al arrancar y regenera el índice automáticamente.

---

## 3. Esquema mínimo en SQLite (Proyección de `events.jsonl`)

1. **`sessions`**: continuidad entre chats (`id`, `mode` [`panoramic` | `targeted`], `goal`, `success_criteria`, `git_ref`, `status` [`active` | `paused` | `completed`], `next_steps_json`, `created_at`, `updated_at`).
2. **`evidence`**: observaciones directas (`id`, `file_path`, `symbol`, `line_start`, `line_end`, `git_ref`, `file_sha256`, `block_sha256`, `analyzer`, `summary`, `raw_json`, `created_at`).
3. **`claims`**: afirmaciones canónicas únicas (`id`, `dimension`, `statement`, `epistemic_kind` [`direct_evidence` | `architectural_inference`], `status` [`evidence_collected` | `analyzed` | `hypothesis_pending` | `verified` | `stale` | `invalidated`], `confidence`, `git_ref`, `updated_at`).
4. **`claim_evidence`**: relación N:M (`claim_id`, `evidence_id`) para evitar duplicar afirmaciones cuando existen múltiples evidencias.
5. **`relations`**: enlaces con doble eje (`id`, `from_ref`, `to_ref`, `epistemic_origin` [`static_reference` | `runtime_observed` | `semantic_inference`], `semantic_type`, `evidence_id`, `git_ref`).
6. **`discrepancies`**: contradicciones, ambigüedades y código muerto sin desambiguar en silencio (`id`, `kind` [`contradiction` | `ambiguity` | `dead_code`], `claim_a_id`, `claim_b_id`, `description`, `status` [`open` | `resolved`], `resolution_note`, `updated_at`).
7. **`twin_projections`**: control de deriva de gemelos `.md` (`source_path`, `twin_path`, `git_ref`, `file_sha256`, `units_json`, `validity` [`fresh` | `stale`], `synced_at`).
8. **`history_events`**: espejo indexado de `events.jsonl` (`seq`, `event_id`, `session_id`, `entity_type`, `entity_id`, `action`, `payload_json`, `git_ref`, `ts`).

---

## 4. Catálogo de las 5 herramientas MCP (Flujo guiado)

### 1. `profile_init`
* **Propósito:** inicializar o cargar el perfil declarativo del proyecto (`.personal-mcp/profile.json`), detectar manifiestos (`Cargo.toml`, `package.json`, `pyproject.toml`, etc.) y configurar reglas de exclusión para `knowledge.db`.
* **Entrada clave:** `repo_path`, `storage_mode` (`in_repo` | `external`), `external_dir` (opcional), `exclude_globs` (opcional).
* **Siguiente paso sugerido:** `context_resume` (si ya existen eventos previos) o `panoramic_scan` (si es un proyecto nuevo).

### 2. `context_resume`
* **Propósito:** punto de entrada al abrir una nueva conversación. Reconstruye `knowledge.db` desde `events.jsonl` si hace falta, compara los `sha256` actuales de archivos con lo registrado, marca como `stale` los `claims` y `twin_projections` afectados y resume el estado vigente.
* **Entrada clave:** `repo_path`, `session_id` (opcional; si se omite, resume la última sesión o estado global).
* **Salida clave:** último objetivo activo, conteo de afirmaciones por estado (`verified`, `hypothesis_pending`, `stale`), discrepancias abiertas y `next_steps` accionables.

### 3. `panoramic_scan`
* **Propósito:** reconocimiento determinista inicial del repositorio sin inventar semántica. Lista archivos relevantes, manifiestos, posibles puntos de entrada, suite de pruebas detectada, zonas omitidas/ciegas (`unresolved`) y calcula su `sha256`.
* **Entrada clave:** `repo_path`, `max_files` (opcional), `include_tests` (bool).
* **Siguiente paso sugerido:** `record_claim` sobre los puntos de entrada o dimensiones prioritarias.

### 4. `record_claim`
* **Propósito:** registrar de forma atómica una evidencia y/o una afirmación canónica (o actualizar su estado) en `events.jsonl` + SQLite, exigiendo procedencia (`file_path`, líneas, `git_ref`, `sha256`) y diferenciando `direct_evidence` de `architectural_inference`. Permite registrar también `relations` o `discrepancies`.
* **Entrada clave:** `repo_path`, `claim_id` (opcional para actualizar), `dimension`, `statement`, `epistemic_kind`, `status`, `evidence` (lista con `file_path`, `line_start`, `line_end`, `symbol`, `summary`), `relations` (opcional), `discrepancy` (opcional).
* **Siguiente paso sugerido:** `twin_sync` cuando existan afirmaciones listas para proyectar o más `record_claim` si quedan hipótesis abiertas.

### 5. `twin_sync`
* **Propósito:** generar o actualizar el archivo gemelo `<archivo>.md` como vista proyectada desde las afirmaciones canónicas vigentes, incluyendo cabecera con `git_ref`, `file_sha256` y estado, fichas de unidades (`L_inicio-L_fin`, `block_sha256`) y separación explícita entre descripción objetiva y señales de auditoría. Si el archivo fuente cambió respecto al último hash, marca las unidades afectadas como `stale` sin sobrescribir silenciosamente.
* **Entrada clave:** `repo_path`, `target_file`, `check_only` (bool, para auditar deriva sin escribir).
* **Siguiente paso sugerido:** revisar fichas `stale` con `record_claim` o continuar con el siguiente archivo prioritario.

---

## 5. Criterio de éxito de la Etapa 1 (Prototipo)
1. El binario Rust compila con `cargo build` y pasa tests de integración sobre un fixture temporal.
2. `Dockerfile` construye una imagen ejecutable en `stdio`, `http` y `cli --json`.
3. Sobre un segundo repositorio prototipo: `profile_init` → `panoramic_scan` → `record_claim` → `twin_sync` funciona de extremo a extremo, detecta `stale` tras editar un archivo y recupera el contexto completo tras borrar `knowledge.db` usando únicamente `events.jsonl`.
