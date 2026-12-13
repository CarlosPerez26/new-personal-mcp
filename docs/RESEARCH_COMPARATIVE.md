# Investigación Comparativa de Sistemas de Ingeniería Asistida por IA

Este documento conserva las **fichas técnicas** de los repositorios externos investigados bajo el marco de cuatro niveles (**Declarado / Implementado / Demostrado / Inferido**) y la matriz de **frontera de responsabilidad**, manteniendo estrictamente separada la **investigación externa** de las decisiones vigentes de [`new-personal-mcp`](../README.md).

> **Frontera con la Etapa 2B:** ningún patrón rescatado aquí modifica automáticamente el alcance de [docs/STAGE2B_CONTRACT.md](STAGE2B_CONTRACT.md). Todo concepto candidato queda registrado como **hipótesis de diseño evaluable** frente a la arquitectura epistemológica de [docs/CAPABILITIES.md](CAPABILITIES.md).

---

## 1. Ficha #1 — `mattpocock/skills` (`dc4eb4d`)

* **Foco:** composición, activación, dependencias y encadenamiento de capacidades.
* **Arquitectura:** colección curada de 41 skills en Markdown (`skills/engineering/`, `productivity/`, `in-progress/`, `misc/`), empaquetada para Claude Code (`.claude-plugin/plugin.json`) y OpenAI (`agents/openai.yaml`), sin servidor MCP ni base de datos propia.

### 1.1 Niveles de conocimiento
| Nivel | Evidencia observada |
| :--- | :--- |
| **Declarado** | Skills *"plug-and-play, not vibe coding"* para cubrir exploración, especificación, tickets, TDD y revisión. |
| **Implementado** | Flujo encadenado mediante punteros (`wayfinder` → `to-spec` → `to-tickets` → `implement-spec` → `code-review`), `disable-model-invocation: true` en transiciones críticas, notas de rechazo en `.out-of-scope/` y `SCOPE.md`, y script `scripts/check-frontmatter.mjs`. |
| **Demostrado** | CI (`.github/workflows/check.yml`) valida únicamente sintaxis YAML y campos `name`/`description` en cada `SKILL.md`. No existen tests automatizados E2E de los flujos ni de los subagentes; la evolución se documenta en `.changeset/` por fallo observado. |
| **Inferido** | Demuestra que **orquestación y conocimiento son capas distintas**: el tracker guarda el estado del trabajo (*work state*), pero no detecta deriva técnica del código (*code truth*). |

### 1.2 Frontera de responsabilidad
| Campo | Análisis |
| :--- | :--- |
| **Responsabilidad interna** | Definir procedimientos en `SKILL.md`, vocabulario (`codebase-design`, `triage-labels`), plantillas de mapa/spec/tickets/wizard y validación de frontmatter. |
| **Responsabilidad delegada** | Al **harness**: herramienta `Skill`, subagentes con worktrees aislados y límites de recursión (rechazado explícitamente en `.out-of-scope/subagent-recursion.md`). Al **tracker**: persistencia de mapas, tickets, bloqueos y asignaciones. |
| **Dependencias externas** | Claude Code / OpenAI Codex harness, `git` (`worktree`), `gh`/`glab` o archivos locales `.scratch/`. |
| **Supuestos operativos** | El proyecto cuenta con issue tracker configurado (`/setup-matt-pocock-skills`) o usa `.scratch/` local. |
| **Límites de autonomía** | `wayfinder`, `to-spec`, `to-tickets`, `implement-spec` y `setup-matt-pocock-skills` exigen invocación humana explícita; HITL obligatorio en tickets `grilling`/`prototype`. |

---

## 2. Ficha #2 — `DietrichGebert/ponytail` (`5cc6136`)

* **Foco:** conversión de principios de simplicidad, revisión y calidad en mecanismos concretos.
* **Arquitectura:** sistema híbrido con **skills/comandos** (7), **runtime de hooks en Node.js** (`SessionStart`, `UserPromptSubmit`), **mapa de símbolos por regex** (`hooks/ponytail-map.js`), adaptadores para >10 harnesses y suite de pruebas + benchmarks agénticos.

### 2.1 Niveles de conocimiento
| Nivel | Evidencia observada |
| :--- | :--- |
| **Declarado** | Modo *"lazy senior dev"* (`lite | full | ultra`) que minimiza código nuevo, tokens, costo y tiempo sin sacrificar corrección ni seguridad. |
| **Implementado** | Escalera de 6 pasos en `skills/ponytail/SKILL.md`; marcador `shortcut: <límite>, <cuándo escalar>`; inyección de mapa de símbolos en `SessionStart` (`ponytail-map.js`, timeout 3 s, fail-open, presupuesto 2,000 chars); prioridad de revisión `correct -> safe -> scale -> tested -> fast -> lean`; regla *"No case, no finding"*; loop de PR con subagente fresco por ronda (`ponytail-task-to-pr`); detector de deriva entre copias (`scripts/check-rule-copies.js`). |
| **Demostrado** | Ejecución directa en VM (`node --test tests/*.test.js`): **272/275** pruebas pasaron (1 fallo en `correctness.test.js` por ausencia de `pandas` en la VM; 2 omitidas). Verifica hooks, persistencia de modo, mapa por regex y sincronización entre copias. Los porcentajes de ahorro (`-53% LOC`, `-45% tokens`, `97% hidden checks`) provienen de sus benchmarks documentados en `benchmarks/README.md` (no re-ejecutados aquí por requerir API keys). |
| **Inferido** | Acompañar reglas de comportamiento con un **mapa estructural determinista** en el arranque evita búsquedas ciegas; exigir un **caso concreto por cada hallazgo** reduce falsos positivos en revisiones. |

### 2.2 Frontera de responsabilidad
| Campo | Análisis |
| :--- | :--- |
| **Responsabilidad interna** | Detectar comandos `/ponytail`, persistir nivel en disco, filtrar reglas por intensidad, generar mapa de símbolos por regex y validar consistencia entre copias de reglas. |
| **Responsabilidad delegada** | Al **harness**: ejecutar hooks, inyectar contexto oculto y proveer subagentes frescos/worktrees. Al **modelo**: seguir la escalera de simplicidad, grepear callers antes de editar y escribir tests mínimos. |
| **Dependencias externas** | Node.js, `git` (`git ls-files`, `worktree`), `gh` CLI (`ponytail-task-to-pr`), APIs LLM (solo para `benchmarks/`). |
| **Supuestos operativos** | El repo cabe dentro de `MAX_FILES=4000` / `3 s` para el mapa; convenciones top-level detectables por regex. |
| **Límites de autonomía** | `ponytail-task-to-pr` exige `disable-model-invocation: true` y confirmación humana antes de pushear o abrir PR; `ponytail ultra` cuestiona alcance antes de implementar. |

---

## 3. Qué rescatar para `new-personal-mcp` (Evaluación comparativa)

| Concepto / Mecanismo | Origen | Evaluación frente a `new-personal-mcp` |
| :--- | :--- | :--- |
| **Punteros de contexto en lugar de duplicación** | `mattpocock/skills` (`wayfinder`, `implement-spec`) | **Compatible y ya alineado:** refuerza que `expand_context` y los gemelos `.md` bajo demanda devuelvan identidades (`symbol_identity`, `claim_id`) y resúmenes acotados en lugar de volcar archivos enteros. |
| **Separación estricta de ejes sin re-rankeo** | `mattpocock/skills` (`code-review`: *Standards* vs. *Spec*) | **Compatible (candidato post-2B / revisión):** útil para evitar que el cumplimiento funcional tape defectos estructurales o viceversa al evaluar discrepancias. |
| **Incertidumbre explícita (*fog of war*)** | `mattpocock/skills` (`wayfinder`) | **Compatible:** converge con nuestros estados `evidence_collected`, `hypothesis_pending` y `ast_scan_truncated` (nunca presentar lo no investigado como `verified`). |
| **Gobernanza de rechazos (`.out-of-scope/`)** | `mattpocock/skills` (`SCOPE.md`) | **Adoptable con mínimo costo:** documentar decisiones negativas evita reabrir diseños descartados en sesiones futuras. |
| **Mapa estructural compacto en arranque** | `DietrichGebert/ponytail` (`ponytail-map.js`) | **Ya superado en precisión por `new-personal-mcp`:** `ponytail` usa regex bajo presupuesto de 2,000 chars; nuestro motor ya dispone de `tree-sitter` + `panoramic_scan` + `expand_context` con `max_scan_files`. |
| **Regla *"No case, no finding"* y orden de severidad** | `DietrichGebert/ponytail` (`ponytail-review`) | **Muy aplicable a Etapa 2B (adaptado):** al registrar `failure_modes` o resolver `discrepancies` (`resolve_discrepancy`), exigir escenario concreto (`trigger` / `rationale` + evidencia) evita hallazgos vagos. |
| **Marcador `shortcut: <límite>, <cuándo escalar>`** | `DietrichGebert/ponytail` (`SKILL.md`) | **Candidato de adaptación futura:** podría mapearse como tipo de nota o decisión consciente en `discrepancies` (`dismissed` con condición de expiración), sin implementarse aún fuera de `STAGE2B_CONTRACT.md`. |
| **Paralelismo en worktrees + merger serializado** | `mattpocock/skills` (`implement-spec`) | **Fuera de alcance del MCP:** pertenece a la capa de orquestación del harness, no al motor de conocimiento `new-personal-mcp`. |
