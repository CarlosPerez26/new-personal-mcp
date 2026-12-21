# Contrato Conceptual de Proyección de Informes IMRyD (`targeted` y Estudios Comparativos)

Este documento define el contrato documental para proyectar conocimiento técnico de `new-personal-mcp` en formato **IMRyD** (**I**ntroducción, **M**étodos, **R**esultados **y D**iscusión), en continuidad con [CAPABILITIES.md](CAPABILITIES.md), [STAGE2B_CONTRACT.md](STAGE2B_CONTRACT.md), [STAGE3_CONTRACT.md](STAGE3_CONTRACT.md) y [RESEARCH_COMPARATIVE.md](RESEARCH_COMPARATIVE.md).

**Regla de alcance y compatibilidad:**
* Este contrato define una **vista de proyección documental de solo lectura** para consumo humano o revisión técnica en investigaciones formales (`targeted`, estudios comparativos y benchmarks).
* **No es obligatorio** para consultas puntuales (identificar una función, consultar una relación o revisar un archivo) ni sustituye el estilo de respuesta directo del agente.
* **No modifica** el esquema de eventos (`schema_version: 1` en `events.jsonl`), las tablas de SQLite (`knowledge.db`), los contratos de herramientas MCP ni el formato de gemelo por archivo (`twin_sync` / `<archivo>.md`).
* **No sustituye** la radiografía de ocho dimensiones para documentación `panoramic` de un sistema completo.
* La generación automática de informes IMRyD por herramienta MCP queda **fuera de alcance**.

---

## 1. Origen de los contenidos y alineación epistémica

> **Origen de los contenidos:** Los campos y conceptos descritos en este contrato no implican necesariamente que existan como entidades, columnas o propiedades estructuradas en `knowledge.db`. Los elementos disponibles en el motor se obtienen mediante consultas a sus capacidades implementadas (`claims`, `logic_specs`, `failure_modes`, `state_machines`, `discrepancies`, `system_surface`, `test_gaps`, `verification_evidence_refs`, `investigation_coverage`, `extraction_capability`, `knowledge_validity` y `project_id` desde `profile.json`). Los conceptos analíticos no estructurados —como `patterns`, `tradeoffs`, `industry_alternatives`, `reproducibility`, `scope` del informe y fecha de proyección— son elaboraciones o metadatos del investigador o agente, sustentados en evidencias disponibles y claramente diferenciados de los datos recuperados del motor.

El principio rector de `new-personal-mcp` exige conservar la separación entre **evidencia descubierta**, **interpretación del agente** y **límites del análisis**. El formato **IMRyD** refuerza esa frontera mediante cuatro compartimentos estancos:

| Sección IMRyD | Contenido permitido en `new-personal-mcp` | Regla de frontera |
| :--- | :--- | :--- |
| **I — Introducción** | Pregunta de investigación `targeted`, criterio de éxito verificable, `project_id`, `git_ref` (`HEAD`), `scope` del informe y superficie delimitada (`file_path`, `symbol_identity`, capacidad). | Define qué se investiga y cómo se sabrá si la pregunta quedó respondida; no adelanta conclusiones. |
| **M — Métodos** | Origen de los datos (campos del motor vs. elaboraciones del investigador), trazabilidad determinista (`analyzer_id`, `extraction_capability`, `reference_extraction_status`, `unresolved_items`, archivos omitidos), obtención y límites de los 5 estados de `test_gaps`, `reproducibility` (entorno, comandos, fixtures documentados por el investigador) y `verification_evidence_refs` (`agent_reported` vs `artifact_backed`). | Expone cobertura real, zonas ciegas y límites probatorios antes de mostrar hallazgos. La ausencia de enlaces estáticos nunca se presenta como ausencia de dependencias o pruebas, ni `artifact_backed` como correspondencia semántica demostrada. |
| **R — Resultados** | **Resultados vigentes:** los tres ejes ortogonales por unidad (`investigation_coverage`, `extraction_capability`, `knowledge_validity`), `claims`, `logic_specs`, `failure_modes` y `state_machines` en estado `analyzed` o `verified` con `direct_evidence` (`file:L_inicio-L_fin`, `symbol_identity`, `git_ref`), estados observados de `test_gaps` y `discrepancies` (`open`).<br>**Auditoría de vigencia (apartado separado):** entidades en estado `stale` o `invalidated` y discrepancias históricas (`resolved` / `dismissed` + `resolution_kind`). | **Prohibido incluir** inferencias arquitectónicas, hipótesis no contrastadas, juicios de diseño o recomendaciones. Las entidades `stale` / `invalidated` y discrepancias históricas se reportan solo en su apartado de auditoría y nunca se mezclan ni cuentan como conocimiento vigente. |
| **y D — Discusión** | `architectural_inference`, clasificación de `patterns` (`Implementado`, `Parcialmente implementado`, `Compatible conceptualmente`, `Ausente o contrario al patrón`), `tradeoffs`, `industry_alternatives`, `hypothesis_pending`, impacto de limitaciones de extracción y de unidades `stale`/`invalidated`, conclusiones y próximos pasos. | Toda interpretación debe referenciar explícitamente los resultados de la sección **R** que la sustentan y señalar cuándo son elaboraciones del investigador. |

---

## 2. Reglas de trazabilidad, rigor probatorio y vigencia

Todo informe IMRyD emitido a partir del conocimiento del motor debe respetar cinco invariantes de [STAGE3_CONTRACT.md](STAGE3_CONTRACT.md):

1. **Anclaje a `git_ref`:** Todo informe declara el `commit_sha` / `git_ref` sobre el cual se proyecta. Si existen unidades afectadas en estado `stale` o `invalidated`, deben declararse explícitamente en **R (Auditoría de vigencia)** y analizar su impacto sobre la validez de las conclusiones en **D**.
2. **Separación de los tres ejes ortogonales:** En **M** (cómo se obtuvieron y sus límites) y en **R** (estado concreto por unidad) se declaran por separado `investigation_coverage`, `extraction_capability` y `knowledge_validity`. Un archivo `.svelte` o con `fallback_used == true` se reporta como `unsupported` / `not_supported_for_references`, nunca como módulo sin dependencias.
3. **Los cinco estados no colapsables de `test_gaps`:** En **M** se documenta cómo se calcularon y sus límites heurísticos; en **R** se reporta el estado observado por unidad sin colapsar `no_test_evidence_observed` con `untested_confirmed`:
   * `test_link_observed`: se observó un vínculo estático con archivo(s) de pruebas (demuestra referencia estructural, no cobertura funcional).
   * `test_execution_reported`: se declaró una ejecución de pruebas (`agent_reported`, `observed_result: "passed"` en `HEAD` vigente).
   * `test_execution_artifact_backed`: existe un artefacto de ejecución cuya integridad fue verificada en disco (`artifact_path` + `artifact_sha256` en `HEAD` vigente).
   * `no_test_evidence_observed`: no se observó enlace estático ni evidencia de ejecución registrada (no demuestra ausencia de pruebas).
   * `untested_confirmed`: se confirmó explícitamente que no existen pruebas para el caso evaluado.
4. **Distinción probatoria de `artifact_backed`:** Verificar la existencia de un archivo, su ruta segura, su `SHA-256` y su correspondencia con `HEAD` demuestra únicamente **integridad del artefacto**. Todo informe debe mantener explícitamente separados:
   * **Integridad del artefacto verificada** (`artifact_integrity_verified`).
   * **Relación estructural observada** entre `test_file` y archivo objetivo (`structural_relation_observed`).
   * **Correspondencia semántica comprobada** entre el caso de prueba y el aspecto verificado (`semantic_correspondence_verified`), que permanece en `false` mientras no exista evidencia específica que la demuestre; nunca se convierte automáticamente `artifact_backed` en cobertura funcional.
5. **Causa demostrada vs. hipótesis:** En análisis de `failure_modes`, **R** solo registra mecanismos y fallos reproducidos con evidencia directa; causas probables, factores asociados e hipótesis abiertas pertenecen exclusivamente a **D**.

---

## 3. Cuándo aplicar IMRyD (y cuándo no)

### Aplica cuando el entregable responde una pregunta o evaluación acotada
* **Investigaciones `targeted`:** diagnóstico de causa raíz (`failure_modes`), auditoría de una máquina de estados o revisión de un flujo crítico.
* **Estudios comparativos y estado del arte:** evolución o síntesis de fichas como [RESEARCH_COMPARATIVE.md](RESEARCH_COMPARATIVE.md), donde el marco **Declarado / Implementado / Demostrado / Inferido** alimenta directamente **R** (Declarado/Implementado/Demostrado) y **D** (Inferido + frontera de responsabilidad).
* **Evaluaciones y benchmarks:** reportes como [BENCHMARK_STAGE2.md](BENCHMARK_STAGE2.md), explicitando hipótesis (**I**), protocolo de medición, fixtures y límites de entorno (**M**), métricas crudas (**R**) y análisis de brechas (**D**).

### No aplica cuando el entregable es consulta puntual, catálogo estructural o vista por archivo
* **Consultas puntuales al agente:** localizar un símbolo, explicar una función o consultar una relación específica en el grafo.
* **Gemelo auditable (`twin_sync` / `<archivo>.md`):** conserva su formato por unidad (`descripción objetiva` + `señales de auditoría`) y control `sha256`.
* **Documentación `panoramic` de sistema completo:** conserva el esquema de ocho dimensiones de [CAPABILITIES.md](CAPABILITIES.md).
* **Almacenamiento canónico interno:** `events.jsonl` y `knowledge.db` mantienen su modelo en grafo e identidades estables sin estructura lineal IMRyD.

---

## 4. Plantilla canónica de informe IMRyD

```markdown
# [Título de la investigación o estudio]

* **Proyecto (`project_id`):** `<id>` *(recuperado de `profile.json`)*
* **Referencia Git (`git_ref`):** `<commit_sha / rama>`
* **Alcance (`scope`):** `<targeted | comparative | benchmark>` — `<archivos / symbol_identity / módulos>` *(metadato del informe)*
* **Fecha de proyección:** `<YYYY-MM-DD>` *(metadato del informe)*

## 1. Introducción (I)
* **Pregunta / Objetivo:** qué problema, mecanismo o hipótesis se investiga.
* **Criterio de éxito verificable:** qué evidencia concreta permite dar por respondida la pregunta.
* **Frontera del alcance:** qué queda dentro y qué queda explícitamente fuera.

## 2. Métodos (M)
* **Origen de los datos:** qué campos provienen directamente del motor (`knowledge.db` / herramientas MCP) y qué apartados corresponden a elaboraciones analíticas del investigador.
* **Extractores, cobertura y zonas ciegas:** `analyzer_id` empleados, distribución de `extraction_capability`, `reference_extraction_status` y listado de `unresolved_items` / archivos omitidos.
* **Metodología de `test_gaps`:** cómo se evaluaron los cinco estados (`test_link_observed`, `test_execution_reported`, `test_execution_artifact_backed`, `no_test_evidence_observed`, `untested_confirmed`) y sus límites heurísticos.
* **Reproducibilidad:** entorno, comandos, fixtures y condiciones documentadas por el investigador.
* **Verificación:** `verification_evidence_refs` (`agent_reported` frente a `artifact_backed`), distinguiendo explícitamente integridad del artefacto (`SHA-256`), relación estructural observada y correspondencia semántica comprobada.

## 3. Resultados (R)
*(Solo hechos observables con procedencia exacta; sin inferencias, juicios de diseño ni recomendaciones).*
* **Ejes ortogonales por unidad:** `investigation_coverage`, `extraction_capability` y `knowledge_validity` declarados explícitamente para cada archivo/unidad evaluada.
* **Resultados vigentes — Evidencias y hallazgos directos:** `claims`, `logic_specs`, `state_machines` y `failure_modes` en estado `analyzed` o `verified` respaldados por `direct_evidence` (`archivo:L_inicio-L_fin`, `symbol_identity`, `git_ref`).
* **Estados observados de `test_gaps`:** clasificación individual por módulo usando los cinco estados no colapsables.
* **Discrepancias abiertas:** `discrepancies` en estado `open`.
* **Auditoría de vigencia (apartado separado):** entidades en estado `stale` o `invalidated`, y discrepancias históricas (`resolved` / `dismissed` con su `resolution_kind`).

## 4. Discusión (D)
* **Inferencias arquitectónicas y patrones:** `architectural_inference` y clasificación de `patterns` (elaboración del investigador sustentada en **R**).
* **Tradeoffs y alternativas:** `tradeoffs` e `industry_alternatives` (elaboración del investigador).
* **Hipótesis pendientes e impacto de límites:** `hypothesis_pending`, impacto de las limitaciones de extracción (`unsupported`, `with_unresolved_references`) y de las unidades `stale` o `invalidated` sobre las conclusiones.
* **Conclusiones y próximos pasos:** respuesta al criterio de éxito de la sección **I** y acciones verificables recomendadas.
```
