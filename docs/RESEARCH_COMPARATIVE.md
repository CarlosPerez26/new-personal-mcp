# Investigación Comparativa de Sistemas de Ingeniería Asistida por IA

Este documento conserva las **fichas técnicas** de los repositorios externos investigados bajo el marco de cuatro niveles (**Declarado / Implementado / Demostrado / Inferido**) y la matriz de **frontera de responsabilidad**, manteniendo estrictamente separada la **investigación externa** del contrato vigente de [`new-personal-mcp`](../README.md).

> **Frontera con la Etapa 2B:** ningún patrón rescatado aquí modifica automáticamente el alcance de [docs/STAGE2B_CONTRACT.md](STAGE2B_CONTRACT.md). Todo concepto candidato queda registrado como **hipótesis de diseño evaluable** frente a [docs/CAPABILITIES.md](CAPABILITIES.md).

---

## 1. Ficha #1 — `mattpocock/skills`

* **Commit investigado:** `dc4eb4d7e5e8c7a6720fb10d7823984ad11b49bf`
* **Foco:** composición, activación, dependencias y encadenamiento de capacidades.
* **Arquitectura:** colección curada de 41 skills en Markdown (`skills/engineering/`, `productivity/`, `in-progress/`, `misc/`), empaquetada para Claude Code (`.claude-plugin/plugin.json`) y OpenAI (`agents/openai.yaml`), sin servidor MCP ni base de datos propia.

### 1.1 Niveles de conocimiento
| Nivel | Evidencia observada |
| :--- | :--- |
| **Declarado (por el autor)** | Skills *"plug-and-play, not vibe coding"* para cubrir exploración, especificación, tickets, TDD y revisión. |
| **Implementado (en código/archivos)** | Flujo encadenado mediante punteros (`wayfinder` → `to-spec` → `to-tickets` → `implement-spec` → `code-review`), `disable-model-invocation: true` en transiciones críticas, notas de rechazo en `.out-of-scope/` y `SCOPE.md`, y script `scripts/check-frontmatter.mjs`. |
| **Demostrado (ejecutado / verificado)** | La CI (`.github/workflows/check.yml`) valida únicamente sintaxis YAML y campos `name`/`description` en cada `SKILL.md`. No existen tests automatizados E2E de los flujos ni de los subagentes; la evolución se documenta en `.changeset/` por fallo observado. |
| **Inferido (análisis propio)** | Sugiere que **orquestación y conocimiento son capas distintas**: el tracker guarda el estado del trabajo (*work state*), pero no detecta deriva técnica del código (*code truth*). |

### 1.2 Frontera de responsabilidad
| Campo | Análisis |
| :--- | :--- |
| **Responsabilidad interna** | Definir procedimientos en `SKILL.md`, vocabulario (`codebase-design`, `triage-labels`), plantillas de mapa/spec/tickets/wizard y validación de frontmatter. |
| **Responsabilidad delegada** | Al **harness**: herramienta `Skill`, subagentes con worktrees aislados y límites de recursión (rechazado explícitamente en `.out-of-scope/subagent-recursion.md`). Al **tracker**: persistencia de mapas, tickets, bloqueos y asignaciones. |
| **Dependencias externas** | Claude Code / OpenAI Codex harness, `git` (`worktree`), `gh`/`glab` o archivos locales `.scratch/`. |
| **Supuestos operativos** | El proyecto cuenta con issue tracker configurado (`/setup-matt-pocock-skills`) o usa `.scratch/` local. |
| **Límites de autonomía** | `wayfinder`, `to-spec`, `to-tickets`, `implement-spec` y `setup-matt-pocock-skills` exigen invocación humana explícita; HITL obligatorio en tickets `grilling`/`prototype`. |

---

## 2. Ficha #2 — `DietrichGebert/ponytail`

* **Commit investigado:** `5cc61361772831d090f2f4c37129580d3be692ff`
* **Foco:** conversión de principios de simplicidad, revisión y calidad en mecanismos concretos.
* **Arquitectura:** sistema híbrido con **skills/comandos** (7), **runtime de hooks en Node.js** (`SessionStart`, `UserPromptSubmit`), **mapa de símbolos por regex** (`hooks/ponytail-map.js`), adaptadores para >10 harnesses y suite de pruebas + benchmarks agénticos.

### 2.1 Niveles de conocimiento
| Nivel | Evidencia observada |
| :--- | :--- |
| **Declarado (por el autor)** | Modo *"lazy senior dev"* (`lite | full | ultra`) que busca minimizar código nuevo, tokens, costo y tiempo sin sacrificar corrección ni seguridad. |
| **Implementado (en código/archivos)** | Escalera de 6 pasos en `skills/ponytail/SKILL.md`; marcador `shortcut: <límite>, <cuándo escalar>`; inyección de mapa de símbolos en `SessionStart` (`ponytail-map.js`, timeout 3 s, fail-open, presupuesto 2,000 chars); prioridad de revisión `correct -> safe -> scale -> tested -> fast -> lean`; regla *"No case, no finding"*; loop de PR con subagente fresco por ronda (`ponytail-task-to-pr`); detector de deriva entre copias (`scripts/check-rule-copies.js`). |
| **Demostrado (ejecutado vs. declarado)** | **Pruebas ejecutadas en esta VM** (`node --test tests/*.test.js`): **272/275** pasaron (1 fallo en `tests/correctness.test.js` por ausencia de `pandas` en la VM; 2 omitidas), verificando hooks, persistencia de modo, mapa por regex y sincronización entre copias. **Benchmarks declarados por el autor** (no reproducidos aquí por requerir API keys): `-53% LOC`, `-45% tokens`, `97% hidden checks` en `benchmarks/README.md`. |
| **Inferido (análisis propio)** | Acompañar reglas de comportamiento con un **mapa estructural ligero en el arranque** orienta la reutilización sin búsquedas previas; exigir un **caso concreto por cada hallazgo** reduce ambigüedad en revisiones. |

### 2.2 Frontera de responsabilidad
| Campo | Análisis |
| :--- | :--- |
| **Responsabilidad interna** | Detectar comandos `/ponytail`, persistir nivel en disco, filtrar reglas por intensidad, generar mapa de símbolos por regex y validar consistencia entre copias de reglas. |
| **Responsabilidad delegada** | Al **harness**: ejecutar hooks, inyectar contexto oculto y proveer subagentes frescos/worktrees. Al **modelo**: seguir la escalera de simplicidad, grepear callers antes de editar y escribir tests mínimos. |
| **Dependencias externas** | Node.js, `git` (`git ls-files`, `worktree`), `gh` CLI (`ponytail-task-to-pr`), APIs LLM (solo para `benchmarks/`). |
| **Supuestos operativos** | El repo cabe dentro de `MAX_FILES=4000` / `3 s` para el mapa; convenciones top-level detectables por regex. |
| **Límites de autonomía** | `ponytail-task-to-pr` exige `disable-model-invocation: true` y confirmación humana antes de pushear o abrir PR; `ponytail ultra` cuestiona alcance antes de implementar. |

---

## 3. Evaluación frente a `new-personal-mcp` (sin comparación directa de rendimiento)

| Concepto / Mecanismo | Origen | Evaluación frente a `new-personal-mcp` |
| :--- | :--- | :--- |
| **Punteros de contexto en lugar de duplicación** | `mattpocock/skills` (`wayfinder`, `implement-spec`) | **Compatible y alineado:** coincide con devolver identidades (`symbol_identity`, `claim_id`) y resúmenes acotados en `expand_context` en lugar de volcar archivos enteros. |
| **Separación estricta de ejes sin re-rankeo** | `mattpocock/skills` (`code-review`: *Standards* vs. *Spec*) | **Compatible (hipótesis post-2B / revisión):** útil para separar conformidad funcional de calidad estructural al evaluar discrepancias. |
| **Incertidumbre explícita (*fog of war*)** | `mattpocock/skills` (`wayfinder`) | **Compatible:** afín a `evidence_collected`, `hypothesis_pending` y `ast_scan_truncated` (distinguir lo no investigado de lo inexistente). |
| **Gobernanza de rechazos (`.out-of-scope/`)** | `mattpocock/skills` (`SCOPE.md`) | **Adoptable como documentación:** registrar decisiones negativas evita reabrir diseños descartados en sesiones futuras. |
| **Mapa estructural rápido (`SessionStart`) vs. Motor AST persistente** | `DietrichGebert/ponytail` (`ponytail-map.js`) | **Objetivos distintos (sin comparación directa):** `ponytail-map.js` prioriza orientación instantánea en 3 s con regex y presupuesto de 2,000 chars sin persistencia; `new-personal-mcp` construye un índice AST persistente (`tree-sitter`) con procedencia, hashes y grafo navegable. No existe un benchmark comparativo directo entre ambos enfoques. |
| **Regla *"No case, no finding"* y orden de severidad** | `DietrichGebert/ponytail` (`ponytail-review`) | **Compatible como criterio de calidad en Etapa 2B:** al registrar `failure_modes` o resolver `discrepancies`, exigir escenario concreto (`trigger` / `rationale` + evidencia) evita hallazgos vagos. |
| **Marcador `shortcut: <límite>, <cuándo escalar>`** | `DietrichGebert/ponytail` (`SKILL.md`) | **Hipótesis futura (fuera de alcance 2B):** podría estudiarse después como anotación de deuda consciente con condición de expiración. |
| **Paralelismo en worktrees + merger serializado** | `mattpocock/skills` (`implement-spec`) | **Fuera de alcance del MCP:** pertenece a la capa de orquestación del harness, no al motor de conocimiento `new-personal-mcp`. |
