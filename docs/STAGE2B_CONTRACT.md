# Contrato Técnico de Etapa 2B — Resolución Formal de Discrepancias y Especificaciones de Comportamiento

Este documento define el contrato técnico previo a la implementación de la **Etapa 2B** de `new-personal-mcp`, en continuidad con [docs/CAPABILITIES.md](CAPABILITIES.md), [docs/MVP_CONTRACT.md](MVP_CONTRACT.md) y [docs/STAGE2_CONTRACT.md](STAGE2_CONTRACT.md).

---

## 1. Propósito y principio epistemológico

La Etapa 2 dotó al motor de adaptadores AST (`tree-sitter` para Rust, TypeScript/JS y Go), identidades estructurales (`symbol_identity`) y navegación inter-archivo (`expand_context`). La **Etapa 2B** convierte ese conocimiento estructural en especificaciones operativas y resoluciones auditables:

1. **Resolución formal de discrepancias (`discrepancies`):** cerrar `contradiction`, `ambiguity` y `dead_code` conservando justificación explícita y evidencia resolutiva en `events.jsonl`.
2. **Entidades canónicas de comportamiento:** modelar `state_machines`, `failure_modes` y `logic_specs` (*Given / When / Then*) ancladas a bloques reales (`symbol_identity`) y protegidas frente a deriva (`stale`).

**Regla invariante:** ninguna herramienta de la Etapa 2B infiere ni marca conocimiento como `verified` automáticamente; toda afirmación o especificación conserva su `epistemic_kind`, su evidencia anclada y su estado de vigencia.

---

## 2. Entidades canónicas y esquema de almacenamiento

Todas las mutaciones se registran primero como eventos inmutables en `.personal-mcp/events.jsonl` y se proyectan en SQLite (`knowledge.db`), permitiendo reconstrucción determinista completa al detectar discrepancia de SHA-256 o ausencia de la base local.

### 2.1 Extensión de `discrepancies`
* `id` (`disc-...`)
* `kind`: `"contradiction"` | `"ambiguity"` | `"dead_code"`
* `status`: `"open"` | `"resolved"` | `"dismissed"`
* `description` (texto de la discrepancia original)
* `resolution_rationale` (nullable, obligatorio al pasar a `"resolved"` o `"dismissed"`)
* `resolving_evidence_id` (nullable, referencia a `evidence.id`)
* `resolved_at` (nullable, timestamp ISO-8601)

### 2.2 `state_machines`
* `id` (`sm-...`)
* `name` (nombre legible de la máquina de estados)
* `symbol_identity` (bloque o unidad principal donde vive la máquina)
* `states_json` (lista de estados identificados)
* `transitions_json` (lista de `{ from, event, to, guard? }`)
* `invariants_json` (invariantes declaradas)
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `evidence_id` (FK a `evidence.id`)

### 2.3 `failure_modes`
* `id` (`fm-...`)
* `symbol_identity` (bloque afectado)
* `trigger` (condición o entrada que dispara el fallo)
* `failure_behavior` (comportamiento observado o documentado ante el fallo)
* `recovery_strategy` (estrategia de recuperación o mitigación)
* `severity`: `"low"` | `"medium"` | `"high"` | `"critical"`
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `evidence_id` (FK a `evidence.id`)

### 2.4 `logic_specs` (*Given / When / Then*)
* `id` (`spec-...`)
* `symbol_identity` (bloque especificado)
* `title` (nombre corto del escenario o contrato)
* `given_clause` (precondiciones)
* `when_clause` (acción o estímulo)
* `then_clause` (postcondición o resultado verificable)
* `status`: `"analyzed"` | `"verified"` | `"stale"` | `"invalidated"`
* `evidence_id` (FK a `evidence.id`)

---

## 3. Herramientas MCP de Etapa 2B

### 3.1 `resolve_discrepancy`
Resuelve formalmente una discrepancia abierta sin borrar su historial original.
* **Entradas:**
  * `repo_path` (obligatorio)
  * `discrepancy_id` (obligatorio)
  * `resolution_status`: `"resolved"` | `"dismissed"` (obligatorio)
  * `rationale` (obligatorio, no vacío)
  * `evidence` (opcional si ya existe evidencia en la discrepancia; obligatorio si se aporta nueva evidencia resolutiva con `file_path`, `line_start`, `line_end`, `symbol`, `summary`)
* **Garantías:**
  * Rechaza resoluciones sin `rationale`.
  * Registra evento `"discrepancy"` con `action: "resolved"` en `events.jsonl`.

### 3.2 `spec_record`
Registra o actualiza una entidad de comportamiento (`state_machine`, `failure_mode` o `logic_spec`) vinculada a evidencia verificada.
* **Entradas:**
  * `repo_path` (obligatorio)
  * `spec_type`: `"state_machine"` | `"failure_mode"` | `"logic_spec"` (obligatorio)
  * `spec_id` (opcional; si se omite genera `sm-...`, `fm-...` o `spec-...`)
  * `symbol_identity` (obligatorio para anclaje estructural)
  * `status`: `"analyzed"` | `"verified"` (por defecto `"analyzed"`)
  * `evidence` (obligatorio: al menos 1 entrada con `file_path`, `summary`, y opcionalmente `line_start`, `line_end`, `symbol`, `symbol_identity`)
  * Campos específicos según `spec_type` (`states`/`transitions`/`invariants`, o `trigger`/`failure_behavior`/`recovery_strategy`/`severity`, o `title`/`given_clause`/`when_clause`/`then_clause`).

### 3.3 `spec_query`
Consulta especificaciones y discrepancias almacenadas sin necesidad de re-explorar todo el repositorio.
* **Entradas:**
  * `repo_path` (obligatorio)
  * `entity_type`: `"all"` | `"discrepancy"` | `"state_machine"` | `"failure_mode"` | `"logic_spec"` (por defecto `"all"`)
  * `symbol_identity` / `file_path` / `status` (filtros opcionales)
  * `include_stale` (bool, por defecto `true`)

---

## 4. Vigencia (`stale`) y detección de deriva

Al ejecutar `context_resume`:
1. `detect_and_mark_stale` evalúa también las entidades `state_machines`, `failure_modes` y `logic_specs` a través de su `evidence_id` (usando `symbol_identity` + `block_sha256` antes de recurrir a `symbol` o rango de líneas).
2. Si el bloque fuente cambia o la identidad desaparece, la entidad pasa a `"stale"` mediante un evento `"status_changed"` en `events.jsonl`.
3. Un comentario o edición ajena al bloque conserva intacta la vigencia de la especificación.

---

## 5. Criterios de aceptación de la Etapa 2B

1. **Persistencia y reconstrucción:** borrar `knowledge.db` y ejecutar `context_resume` reconstruye íntegramente `discrepancies` (incluidas resoluciones), `state_machines`, `failure_modes` y `logic_specs` desde `events.jsonl`.
2. **Integridad de resolución:** `resolve_discrepancy` rechaza cierres sin `rationale` y conserva trazabilidad hacia la evidencia resolutiva.
3. **Deriva por bloque:** modificar el bloque anclado invalida (`stale`) las especificaciones dependientes; modificar comentarios externos al bloque preserva su vigencia.
4. **Transportes y cero regresiones:** todas las herramientas de Etapa 2B operan vía `stdio`, `Streamable HTTP` y `CLI call`, manteniendo en verde las 25 pruebas de integración previas.
