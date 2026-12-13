# Contrato Técnico de Etapa 2B — Resolución Formal de Discrepancias y Especificaciones de Comportamiento

Este documento define el contrato técnico previo a la implementación de la **Etapa 2B** de `new-personal-mcp`, en continuidad con [docs/CAPABILITIES.md](CAPABILITIES.md), [docs/MVP_CONTRACT.md](MVP_CONTRACT.md) y [docs/STAGE2_CONTRACT.md](STAGE2_CONTRACT.md).

---

## 1. Propósito y principio epistemológico

La Etapa 2 dotó al motor de adaptadores AST (`tree-sitter` para Rust, TypeScript/JS y Go), identidades estructurales (`symbol_identity`) y navegación inter-archivo (`expand_context`). La **Etapa 2B** convierte ese conocimiento estructural en especificaciones operativas y resoluciones auditables:

1. **Resolución formal de discrepancias (`discrepancies`):** cerrar `contradiction`, `ambiguity` y `dead_code` conservando justificación explícita y evidencia resolutiva en `events.jsonl`.
2. **Entidades canónicas de comportamiento:** modelar `state_machines`, `failure_modes` y `logic_specs` (*Given / When / Then*) ancladas a uno o varios bloques reales (`symbol_identity`) y protegidas frente a deriva (`stale`).

**Regla invariante:** ninguna herramienta de la Etapa 2B promueve conocimiento a `verified` automáticamente; toda entidad nace como `"analyzed"` salvo que cumpla explícitamente los criterios de verificación de la sección 4.

---

## 2. Contrato mínimo de eventos, versionado, idempotencia y reconstrucción

Todas las mutaciones de Etapa 2B se escriben primero en `.personal-mcp/events.jsonl` (fuente de verdad append-only) y se proyectan en SQLite (`knowledge.db`).

### 2.1 Sobre mínimo de evento (`HistoryEvent`)
Cada línea JSONL incluye:
* `schema_version`: entero (`1` para Etapa 1/2/2B; eventos sin este campo se interpretan como `schema_version: 1` por compatibilidad retroactiva).
* `event_id`: identificador único (`ev-...`, `evt-...`, UUID) que garantiza idempotencia en re-ingesta.
* `session_id`: identificador de sesión origen (o `"system-drift-check"` para transiciones automáticas a `stale`).
* `entity_type`: `"discrepancy"` | `"state_machine"` | `"failure_mode"` | `"logic_spec"` | `"evidence"`.
* `entity_id`: identificador estable de la entidad (`disc-...`, `sm-...`, `fm-...`, `spec-...`, `ev-...`).
* `action`: acción explícita y coherente con el estado (`"created"`, `"upserted"`, `"resolved"`, `"dismissed"`, `"status_changed"`).
* `payload`: objeto JSON específico de la entidad y versión.
* `git_ref` y `ts` (ISO-8601 UTC).

### 2.2 Idempotencia y reconstrucción determinista
* **Idempotencia:** `history_events.event_id` es `UNIQUE`; al reconstruir desde `events.jsonl`, un `event_id` repetido se ignora (`INSERT OR IGNORE`) sin duplicar proyecciones.
* **Proyección determinista:** las tablas `discrepancies`, `state_machines`, `failure_modes`, `logic_specs` y `spec_evidence` se actualizan mediante `INSERT ... ON CONFLICT(id) DO UPDATE` siguiendo el orden estricto de `seq` en `events.jsonl`.
* **Reconstrucción:** si `knowledge.db` no existe o el SHA-256 de `events.jsonl` difiere del almacenado en `sync_meta`, el motor borra las tablas proyectadas y re-ejecuta el historial completo desde la línea 1 hasta la N, produciendo exactamente el mismo estado SQLite.

---

## 3. Entidades canónicas y esquema SQLite

### 3.1 Extensión de `discrepancies`
* `id` (`disc-...`)
* `kind`: `"contradiction"` | `"ambiguity"` | `"dead_code"`
* `status`: `"open"` | `"resolved"` | `"dismissed"`
* `description` (texto de la discrepancia original)
* `resolution_rationale` (nullable; obligatorio cuando `status` es `"resolved"` o `"dismissed"`)
* `resolving_evidence_id` (nullable; referencia a `evidence.id`)
* `resolved_at` (nullable; timestamp ISO-8601)

### 3.2 `state_machines`
* `id` (`sm-...`)
* `name` (nombre legible de la máquina de estados)
* `symbol_identity` (bloque principal donde vive la máquina)
* `related_identities_json` (lista JSON opcional de otros `symbol_identity` involucrados)
* `states_json` (lista de estados identificados)
* `transitions_json` (lista de `{ from, event, to, guard? }`)
* `invariants_json` (invariantes declaradas)
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `verification_basis` (nullable; requerido solo si `status == "verified"`)

### 3.3 `failure_modes`
* `id` (`fm-...`)
* `symbol_identity` (bloque principal afectado)
* `related_identities_json` (lista JSON opcional de bloques relacionados)
* `trigger` (condición o entrada que dispara el fallo)
* `failure_behavior` (comportamiento observado o documentado ante el fallo)
* `recovery_status`: `"implemented"` | `"partial"` | `"none_observed"` (permite declarar explícitamente la ausencia de mitigación sin inventar una estrategia)
* `recovery_strategy` (nullable; obligatorio si `recovery_status` es `"implemented"` o `"partial"`, `null` si es `"none_observed"`)
* `severity`: `"low"` | `"medium"` | `"high"` | `"critical"`
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `verification_basis` (nullable; requerido solo si `status == "verified"`)

### 3.4 `logic_specs` (*Given / When / Then*)
* `id` (`spec-...`)
* `symbol_identity` (bloque principal especificado)
* `related_identities_json` (lista JSON opcional de bloques colaboradores)
* `title` (nombre corto del escenario o contrato)
* `given_clause` (precondiciones)
* `when_clause` (acción o estímulo)
* `then_clause` (postcondición o resultado verificable)
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `verification_basis` (nullable; requerido solo si `status == "verified"`)

### 3.5 Relación N:M con evidencias (`spec_evidence`)
Para vincular una entidad con **múltiples evidencias y bloques estructurales** (p. ej. una máquina de estados o escenario distribuido en varios archivos):
```sql
CREATE TABLE IF NOT EXISTS spec_evidence (
    spec_id TEXT NOT NULL,
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (spec_id, evidence_id)
);
```
Al actualizar una entidad (`action: "upserted"`), se reemplazan sus vínculos en `spec_evidence` con los `evidence_ids` vigentes del evento, manteniendo la misma semántica que `claim_evidence`.

---

## 4. Criterios para alcanzar el estado `verified`

Ninguna entidad (`state_machine`, `failure_mode`, `logic_spec`) puede quedar en `status: "verified"` por defecto ni por mera extracción sintáctica. Para aceptar `status: "verified"` en `spec_record`, deben cumplirse **las tres condiciones**:
1. **Anclaje estructural vigente:** `symbol_identity` (y cada elemento de `related_identities`, si existe) debe existir actualmente en el índice AST del repositorio (o justificarse explícitamente si pertenece a un archivo no-AST soportado por fallback).
2. **Evidencia fresca vinculada:** debe tener al menos una entrada en `spec_evidence` cuyo `file_sha256` y `block_sha256` coincidan con el estado actual en disco.
3. **Base de verificación explícita (`verification_basis`):** debe aportar una justificación concreta no vacía (`"test_observed"`, `"runtime_trace"` o `"deterministic_proof"` con referencia al test, traza o invariante comprobada). Si falta `verification_basis`, la herramienta rechaza `status: "verified"` (o exige usar `"analyzed"`).

---

## 5. Herramientas MCP de Etapa 2B

### 5.1 `resolve_discrepancy`
Resuelve formalmente una discrepancia abierta sin borrar su historial original.
* **Entradas:**
  * `repo_path` (obligatorio)
  * `discrepancy_id` (obligatorio)
  * `resolution_status`: `"resolved"` | `"dismissed"` (obligatorio)
  * `rationale` (obligatorio, no vacío)
  * `evidence` (opcional si ya existe evidencia en la discrepancia; obligatorio si se aporta nueva evidencia resolutiva)
* **Garantías:**
  * Rechaza resoluciones sin `rationale` o sobre `discrepancy_id` inexistente.
  * Registra evento en `events.jsonl` con `entity_type: "discrepancy"` y **`action` idéntico a `resolution_status`** (`"resolved"` o `"dismissed"`), preservando `resolution_rationale` y `resolving_evidence_id`.

### 5.2 `spec_record`
Registra o actualiza una entidad de comportamiento (`state_machine`, `failure_mode` o `logic_spec`) vinculada a una o múltiples evidencias.
* **Entradas:**
  * `repo_path` (obligatorio)
  * `spec_type`: `"state_machine"` | `"failure_mode"` | `"logic_spec"` (obligatorio)
  * `spec_id` (opcional; si se omite genera `sm-...`, `fm-...` o `spec-...`)
  * `symbol_identity` (obligatorio) y `related_identities` (opcional, array)
  * `status`: `"analyzed"` | `"verified"` (por defecto `"analyzed"`; `"verified"` exige `verification_basis`)
  * `verification_basis` (opcional, obligatorio si `status == "verified"`)
  * `evidence` (obligatorio: >= 1 entrada; soporta múltiples evidencias y bloques)
  * Campos específicos según `spec_type` (en `failure_mode`, exige `recovery_status`: `"implemented" | "partial" | "none_observed"`).

### 5.3 `spec_query`
Consulta especificaciones y discrepancias almacenadas sin necesidad de re-explorar todo el repositorio.
* **Entradas:**
  * `repo_path` (obligatorio)
  * `entity_type`: `"all"` | `"discrepancy"` | `"state_machine"` | `"failure_mode"` | `"logic_spec"` (por defecto `"all"`)
  * `symbol_identity` / `file_path` / `status` (filtros opcionales)
  * `include_stale` (bool, por defecto `true`)

---

## 6. Vigencia (`stale`) y detección de deriva

Al ejecutar `context_resume`:
1. `detect_and_mark_stale` evalúa `state_machines`, `failure_modes` y `logic_specs` a través de **todas** sus evidencias en `spec_evidence` (usando `symbol_identity` + `block_sha256` antes de recurrir a `symbol` o rango de líneas).
2. Si cualquiera de los bloques anclados cambia o desaparece su `symbol_identity`, la entidad pasa a `"stale"` mediante un evento `"status_changed"` en `events.jsonl`.
3. Un comentario o edición ajena a los bloques vinculados conserva intacta la vigencia de la especificación.

---

## 7. Criterios de aceptación de la Etapa 2B

1. **Persistencia, idempotencia y reconstrucción:** borrar `knowledge.db` y ejecutar `context_resume` reconstruye íntegramente `discrepancies` (incluidas resoluciones `resolved`/`dismissed`), `state_machines`, `failure_modes`, `logic_specs` y `spec_evidence` desde `events.jsonl`, ignorando `event_id` duplicados.
2. **Integridad de resolución y `verified`:** `resolve_discrepancy` rechaza cierres sin `rationale` y conserva `action` coherente con `resolution_status`; `spec_record` rechaza `status: "verified"` sin `verification_basis` y permite `recovery_status: "none_observed"` en `failure_modes`.
3. **Multi-evidencia y deriva por bloque:** modificar cualquiera de los bloques vinculados en `spec_evidence` invalida (`stale`) las especificaciones dependientes; modificar comentarios externos preserva su vigencia.
4. **Transportes y cero regresiones:** todas las herramientas de Etapa 2B operan vía `stdio`, `Streamable HTTP` y `CLI call`, manteniendo en verde las 25 pruebas de integración previas.
