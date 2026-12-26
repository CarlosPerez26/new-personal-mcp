# Contrato Técnico de Etapa 2B — Resolución Formal de Discrepancias y Especificaciones de Comportamiento

Este documento define el contrato técnico previo a la implementación de la **Etapa 2B** de `new-personal-mcp`, en continuidad con [docs/CAPABILITIES.md](CAPABILITIES.md), [docs/MVP_CONTRACT.md](MVP_CONTRACT.md) y [docs/STAGE2_CONTRACT.md](STAGE2_CONTRACT.md).

---

## 1. Propósito y principio epistemológico

La Etapa 2 dotó al motor de adaptadores AST (`tree-sitter` para Rust, TypeScript/JS y Go), identidades estructurales (`symbol_identity`) y navegación inter-archivo (`expand_context`). La **Etapa 2B** convierte ese conocimiento estructural en especificaciones operativas y resoluciones auditables:

1. **Resolución formal de discrepancias (`discrepancies`):** cerrar `contradiction`, `ambiguity` y `dead_code` conservando justificación explícita y evidencia resolutiva en `events.jsonl`.
2. **Entidades canónicas de comportamiento:** modelar `state_machines`, `failure_modes` y `logic_specs` (*Given / When / Then*) ancladas a uno o varios bloques reales (`symbol_identity`) y protegidas frente a deriva (`stale`).

**Regla invariante:** ninguna herramienta de la Etapa 2B promueve conocimiento a `verified` automáticamente; toda entidad nace como `"analyzed"` salvo que cumpla explícitamente los criterios de verificación de la sección 4.

---

## 2. Contrato mínimo de eventos, versionado, idempotencia y concurrencia

Todas las mutaciones de Etapa 2B se escriben primero en `.personal-mcp/events.jsonl` (fuente de verdad append-only) y se proyectan en SQLite (`knowledge.db`).

### 2.1 Sobre mínimo de evento (`HistoryEvent`)
Cada línea JSONL incluye:
* `schema_version`: entero (`1` para Etapa 1/2/2B; eventos sin este campo se interpretan como `schema_version: 1` por compatibilidad retroactiva).
* `event_id`: identificador único (`ev-...`, `evt-...`, UUID) que garantiza idempotencia en re-ingesta.
* `session_id`: identificador de sesión origen (o `"system-drift-check"` para transiciones automáticas a `stale`).
* `entity_type`: `"discrepancy"` | `"state_machine"` | `"failure_mode"` | `"logic_spec"` | `"evidence"`.
* `entity_id`: identificador estable de la entidad (`disc-...`, `sm-...`, `fm-...`, `spec-...`, `ev-...`).
* `action`: acción explícita y coherente con el estado (`"created"`, `"upserted"`, `"resolved"`, `"dismissed"`, `"status_changed"`, `"invalidated"`).
* `payload`: objeto JSON específico de la entidad y versión.
* `git_ref` y `ts` (ISO-8601 UTC).

### 2.2 Concurrencia, idempotencia y reconstrucción determinista
* **Lock de escritura concurrente:** toda operación de escritura adquiere un lock exclusivo en `.personal-mcp/.lock` antes de añadir la línea completa a `events.jsonl` (flush inmediato) y proyectarla en SQLite dentro de una transacción `BEGIN IMMEDIATE ... COMMIT`.
* **Recuperación ante interrupción:** si una sesión se interrumpe tras escribir la línea en `events.jsonl` pero antes de confirmar en SQLite, la siguiente apertura detecta la diferencia de SHA-256 entre `events.jsonl` y `sync_meta` y reconstruye SQLite determinísticamente. Las líneas parciales truncadas al final de `events.jsonl` se detectan explícitamente como error de integridad en lugar de ignorarse en silencio.
* **Idempotencia:** `history_events.event_id` es `UNIQUE`; al reconstruir desde `events.jsonl`, un `event_id` repetido se ignora (`INSERT OR IGNORE`) sin duplicar proyecciones.
* **Proyección determinista:** las tablas `discrepancies`, `state_machines`, `failure_modes`, `logic_specs` y `spec_evidence` se actualizan mediante `INSERT ... ON CONFLICT(id) DO UPDATE` siguiendo el orden estricto de `seq` en `events.jsonl`.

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
* `verification_basis`, `verification_scope`, `verified_aspects_json`, `invalidation_reason` (nullables según estado)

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
* `verification_basis`, `verification_scope`, `verified_aspects_json`, `invalidation_reason` (nullables según estado)

### 3.4 `logic_specs` (*Given / When / Then*)
* `id` (`spec-...`)
* `symbol_identity` (bloque principal especificado)
* `related_identities_json` (lista JSON opcional de bloques colaboradores)
* `title` (nombre corto del escenario o contrato)
* `given_clause` (precondiciones)
* `when_clause` (acción o estímulo)
* `then_clause` (postcondición o resultado verificable)
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `verification_basis`, `verification_scope`, `verified_aspects_json`, `invalidation_reason` (nullables según estado)

### 3.5 Relación trazable N:M con evidencias y aspectos (`spec_evidence`)
Para vincular una entidad con **múltiples evidencias y bloques estructurales** sabiendo qué evidencia respalda qué bloque y qué parte de la especificación:
```sql
CREATE TABLE IF NOT EXISTS spec_evidence (
    spec_id TEXT NOT NULL,
    evidence_id TEXT NOT NULL,
    symbol_identity TEXT,
    covers_aspect TEXT NOT NULL DEFAULT 'whole_entity',
    PRIMARY KEY (spec_id, evidence_id, covers_aspect)
);
```
* `covers_aspect`: identifica la parte respaldada (`"whole_entity"`, `"transition:<from>-><to>"`, `"invariant:<idx>"`, `"trigger"`, `"recovery"`, `"given"`, `"when"`, `"then"`).
* Al actualizar una entidad (`action: "upserted"`), se reemplazan sus vínculos en `spec_evidence` con los `evidence_links` vigentes del evento, manteniendo la misma semántica que `claim_evidence`.

---

## 4. Ciclo de vida (`analyzed`, `verified`, `stale`, `invalidated`)

```
analyzed ──(cumple 3 criterios)──▶ verified
   │                                  │
   └──────(bloque cambia/desaparece)──┴──▶ stale ──(spec_record con evidencia fresca)──▶ analyzed / verified
                                              │
                                              └──(refutada o reemplazada)──▶ invalidated (terminal)
```

### 4.1 Criterios para alcanzar `verified` y alcance parcial
Ninguna entidad puede quedar en `status: "verified"` por defecto ni por mera extracción sintáctica. Para aceptar `status: "verified"` en `spec_record`, deben cumplirse **las tres condiciones**:
1. **Anclaje estructural vigente:** `symbol_identity` (y cada elemento de `related_identities`, si existe) debe existir actualmente en el índice AST del repositorio (o justificarse explícitamente si pertenece a un archivo no-AST).
2. **Evidencia fresca vinculada:** debe tener al menos una entrada en `spec_evidence` cuyo `file_sha256` y `block_sha256` coincidan con el estado actual en disco.
3. **Base y alcance explícitos (`verification_basis` + `verification_scope`):**
   * `verification_basis`: `"test_observed"` | `"runtime_trace"` | `"deterministic_proof"` con referencia concreta.
   * `verification_scope`: `"full_entity"` (todas las partes/transiciones verificadas) o `"partial_aspect"` (junto a `verified_aspects`: lista de aspectos verificados, ej. `["transition:open->closed"]`, dejando el resto explícitamente sin verificar).

### 4.2 Diferencia entre `stale` e `invalidated`
* **`stale` (suspensión reversible por deriva):** el código vinculado cambió o desapareció. La entidad se conserva (con su historial) para re-evaluación. Puede volver a `"analyzed"` o `"verified"` ejecutando `spec_record` con el mismo `spec_id`, nuevas evidencias frescas (y nueva `verification_basis` si pasa a `"verified"`), registrando un evento `"upserted"` sin perder los eventos previos.
* **`invalidated` (cierre terminal por refutación o reemplazo):** la especificación fue refutada conceptualmente o reemplazada por otra entidad. Requiere `invalidation_reason` mediante evento `"invalidated"` y no vuelve a `"verified"` (si surge un diseño nuevo, se crea una nueva entidad con nuevo ID).

---

## 5. Herramientas MCP de Etapa 2B

### 5.1 `resolve_discrepancy`
Resuelve formalmente una discrepancia abierta sin borrar su historial original.
* **Entradas:** `repo_path`, `discrepancy_id`, `resolution_status` (`"resolved"` | `"dismissed"`), `rationale` (obligatorio, no vacío), `evidence` (opcional si ya existe evidencia; obligatorio si se aporta nueva evidencia resolutiva).
* **Garantías:** rechaza resoluciones sin `rationale` o sobre `discrepancy_id` inexistente; registra evento en `events.jsonl` con `entity_type: "discrepancy"` y **`action` idéntico a `resolution_status`** (`"resolved"` o `"dismissed"`).

### 5.2 `spec_record`
Registra, actualiza o invalida una entidad de comportamiento (`state_machine`, `failure_mode` o `logic_spec`).
* **Entradas:** `repo_path`, `spec_type`, `spec_id` (opcional), `symbol_identity`, `related_identities` (opcional), `status` (`"analyzed"` | `"verified"` | `"invalidated"`, por defecto `"analyzed"`), `verification_basis` / `verification_scope` / `verified_aspects` (si `status == "verified"`), `invalidation_reason` (si `status == "invalidated"`), `evidence` (lista con `file_path`, `summary`, opcionales `symbol_identity` y `covers_aspect`), y campos específicos según `spec_type` (en `failure_mode`, `recovery_status`: `"implemented" | "partial" | "none_observed"`).

### 5.3 `spec_query`
Consulta especificaciones y discrepancias almacenadas sin re-explorar el repositorio.
* **Entradas:** `repo_path`, `entity_type` (`"all"` | `"discrepancy"` | `"state_machine"` | `"failure_mode"` | `"logic_spec"`), filtros opcionales (`symbol_identity`, `file_path`, `status`, `include_stale` por defecto `true`).

---

## 6. Vigencia (`stale`) y detección de deriva

Al ejecutar `context_resume`:
1. `detect_and_mark_stale` evalúa `state_machines`, `failure_modes` y `logic_specs` a través de **todas** sus evidencias en `spec_evidence` (usando `symbol_identity` + `block_sha256` antes de recurrir a `symbol` o rango de líneas).
2. Si cualquiera de los bloques anclados cambia o desaparece su `symbol_identity`, la entidad pasa a `"stale"` mediante un evento `"status_changed"` en `events.jsonl`.
3. Un comentario o edición ajena a los bloques vinculados conserva intacta la vigencia de la especificación.

---

## 7. Criterios de aceptación de la Etapa 2B

1. **Persistencia, concurrencia, idempotencia y reconstrucción:** borrar `knowledge.db` y ejecutar `context_resume` reconstruye íntegramente `discrepancies`, `state_machines`, `failure_modes`, `logic_specs` y `spec_evidence` desde `events.jsonl`, ignorando `event_id` duplicados y manteniendo integridad bajo lock `.personal-mcp/.lock`.
2. **Ciclo de vida y alcance de `verified`:** `spec_record` rechaza `status: "verified"` sin `verification_basis`/`verification_scope`, soporta `partial_aspect`, permite re-verificar una entidad `stale` conservando historial, y distingue `invalidated` como estado terminal.
3. **Trazabilidad en `spec_evidence` y deriva por bloque:** cada evidencia vincula su `symbol_identity` y `covers_aspect`; modificar cualquiera de los bloques vinculados invalida (`stale`) las especificaciones dependientes; modificar comentarios externos preserva su vigencia.
4. **Transportes y cero regresiones:** todas las herramientas de Etapa 2B operan vía `stdio`, `Streamable HTTP` y `CLI call`, manteniendo en verde las 25 pruebas de integración previas.

---

## 8. Concurrencia multiproceso (R2) y recuperación manual ante registros inválidos (C1)

1. **Lotes atómicos bajo `FileLock` (`record_events_batch_with`):** las operaciones compuestas (`resolve_discrepancy`, `record_claim`, `spec_record`, `panoramic_scan`, `detect_and_mark_stale`) adquieren `.personal-mcp/.lock` una sola vez, sincronizan SQLite, validan precondiciones dentro del bloqueo (ej. `discrepancy.status == "open"`), escriben y sincronizan el lote en `events.jsonl` y proyectan en una única transacción `BEGIN IMMEDIATE ... COMMIT`.
2. **Fallo SQLite tras persistir `events.jsonl`:** si la proyección SQLite falla después de `sync_data()` en `events.jsonl`, el motor intenta resincronizar desde `events.jsonl`. Si la resincronización también falla, devuelve un error explícito indicando que los eventos **ya quedaron persistidos en `events.jsonl`** y que **no debe reintentarse ciegamente** la operación antes de ejecutar `context_resume` (para evitar duplicaciones semánticas).
3. **Política C1 ante líneas JSON inválidas o truncadas en `events.jsonl`:** `sync_from_events_if_needed` rechaza cualquier línea JSON inválida sin modificar automáticamente `events.jsonl`, reportando el número de línea, si corresponde a la última línea no vacía o a una línea intermedia, y el motivo de parseo. **Recuperación manual:** (a) crear copia de respaldo de `events.jsonl`, (b) inspeccionar y reparar o extraer la cola dañada en el número de línea reportado, y (c) ejecutar `context_resume` para reconstruir `knowledge.db`.
