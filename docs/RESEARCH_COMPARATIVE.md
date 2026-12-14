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
| **Demostrado (ejecutado vs. declarado)** | **Pruebas ejecutadas manualmente en esta VM (no en CI de `new-personal-mcp`):** `node --test tests/*.test.js` (**272/275** pasaron; 1 fallo en `tests/correctness.test.js` por ausencia de `pandas` en la VM; 2 omitidas) + `npm test --prefix pi-extension` (**30/30** pasaron), verificando hooks, persistencia de modo, mapa por regex, adaptadores y sincronización entre copias. `tests/band.test.tsx` existe en el repo pero no forma parte del glob `tests/*.test.js`. **Benchmarks declarados por el autor** (no reproducidos aquí por requerir API keys): `-53% LOC`, `-45% tokens`, `-26% costo`, `97% hidden checks` en `benchmarks/results/2026-10-07-agentic.md`. |
| **Inferido (análisis propio)** | Acompañar reglas de comportamiento con un **mapa estructural ligero en el arranque** orienta la reutilización sin búsquedas previas; exigir un **caso concreto por cada hallazgo** reduce ambigüedad en revisiones. |

### 2.2 Frontera de responsabilidad
| Campo | Análisis |
| :--- | :--- |
| **Responsabilidad interna** | Detectar comandos `/ponytail`, persistir nivel en disco, filtrar reglas por intensidad, generar mapa de símbolos por regex y validar consistencia entre copias de reglas. |
| **Responsabilidad delegada** | Al **harness**: ejecutar hooks, inyectar contexto oculto y proveer subagentes frescos/worktrees. Al **modelo**: seguir la escalera de simplicidad, grepear callers antes de editar y escribir tests mínimos. |
| **Dependencias externas** | Node.js, `git` (`git ls-files`, `worktree`), `gh` CLI (`ponytail-task-to-pr`), APIs LLM (solo para `benchmarks/`). |
| **Supuestos operativos** | El repo cabe dentro de `MAX_FILES=4000` / `3 s` para el mapa; convenciones top-level detectables por regex. |
| **Límites de autonomía** | `ponytail-task-to-pr` exige `disable-model-invocation: true` y confirmación humana antes de pushear o abrir PR; `ponytail ultra` cuestiona alcance antes de implementar. |

### 2.3 Runtime y ciclo de ejecución (`hooks/`)
1. **`SessionStart` (`hooks/ponytail-activate.js`):** lee modo por defecto (`getDefaultMode()`), escribe flag atómico (`setMode`), filtra `skills/ponytail/SKILL.md` mediante `ponytail-instructions.js` (`filterSkillBodyForMode`), ejecuta `ponytail-map.js` (timeout 3 s, fail-open) si `mode !== 'review' && PONYTAIL_MAP !== '0'`, verifica `statusLine` en `settings.json` (con `isShellSafe`) y emite salida vía `writeHookOutput`.
2. **`UserPromptSubmit` (`hooks/ponytail-mode-tracker.js`):** lee `stdin` (eliminando BOM UTF-8, con fallback `setTimeout(..., 1000)` por bloqueo de PowerShell `#443/#790`), detecta `/ponytail [lite|full|ultra|off|default|band]` y frases exactas `stop ponytail` / `normal mode`, actualiza estado y emite confirmación o ruleset según host (en Qoder, que carece de `SessionStart`, inyecta el ruleset en cada turno).
3. **`SubagentStart` (`hooks/ponytail-subagent.js`):** lee `readMode()`; si está activo, inyecta las mismas instrucciones al subagente. Si existe `PONYTAIL_SUBAGENT_MATCHER`, evalúa `agent_type` dentro de `vm.runInNewContext(..., { timeout: 100 })` (fail-open ante error o timeout).

### 2.4 Anatomía de las capacidades (`skills/`)
* **`ponytail-review`:** lectura de diff + callers + `README`/deploy para estimar carga; 6 categorías en orden estricto (`Bug -> Risk -> Scale -> Missing test -> Speed -> Lean`); regla *"No case, no finding"*; formato de 4 partes por hallazgo; veredicto sin efectos secundarios.
* **`ponytail-audit`:** auditoría one-shot de repositorio completo (tope 20 hallazgos, mismo orden de severidad); respeta marcadores `shortcut:` salvo si la carga esperada cruza el límite; sin cambios en disco.
* **`ponytail-debt`:** escaneo determinista con `git grep --no-index --exclude-standard -nE '(#|//|/[*]) ?(shortcut|ponytail):'`; extrae techo (`ceiling`) y disparador (`upgrade`), etiqueta `no-trigger` si falta disparador; solo escribe si el usuario pide persistir (`PONYTAIL-DEBT.md`).
* **`ponytail-gain`:** tarjeta one-shot con los promedios publicados del benchmark (`benchmarks/results/2026-10-07-agentic.md`); prohíbe inventar ahorros locales por repo (*Honesty boundary*) y remite a `/ponytail-debt` y `/ponytail-audit`.
* **`ponytail-task-to-pr`:** `disable-model-invocation: true`; requiere `git` + `gh` + `ponytail-review`; crea worktree + rama; implementa y valida tests/linters; abre PR y ejecuta hasta 10 rondas creando un subagente **sin historial** por ronda, publicando comentarios inline vía `gh api`, manteniendo lista de decisiones rechazadas y dejando abiertos los hilos humanos rechazados.

### 2.5 Adaptadores multi-harness y sincronización
* **Tres niveles de integración (`docs/agent-portability.md`):**
  1. *Plugin + Hooks:* Claude Code, Codex, Qoder, Cursor, CodeBuddy, OpenCode/Kilo, Pi/OMP, Hermes (`writeHookOutput` adapta JSON/texto por host: `additionalContext`, `hookSpecificOutput`, `additional_context` + `continue: true`, o stdout plano).
  2. *Plugin/Extension sin hooks:* Gemini CLI, Qwen Code, Kimi Code, Devin, Antigravity CLI, Grok, Goose (`AGENTS.md` + `skills/`/`commands/`).
  3. *Instruction-tier:* Windsurf, Cline, Copilot, Zed, Amp, Junie, Jules, etc. (`AGENTS.md` o copias compactas).
* **Control de deriva (`scripts/check-rule-copies.js`):** compara byte a byte `.cursor/rules/ponytail.mdc`, `.windsurf/rules/ponytail.md`, `.clinerules/ponytail.md`, `.agents/rules/ponytail.md`, `.qoder/rules/ponytail.md`, `.github/copilot-instructions.md` y `.kiro/steering/ponytail.md` contra `AGENTS.md`, además de verificar invariantes textuales entre `SKILL.md` y `AGENTS.md`.

### 2.6 Persistencia y ciclo de modos (`off`, `lite`, `full`, `ultra`)
* **Resolución de default (`ponytail-config.js`):** `PONYTAIL_DEFAULT_MODE` → `$XDG_CONFIG_HOME/ponytail/config.json` (`~/.config/ponytail/config.json` o `%APPDATA%\ponytail\config.json`) → `'full'`.
* **Persistencia de sesión (`ponytail-runtime.js`):** `writeModeFlag` crea archivo temporal (`0o600`, `wx`) y ejecuta `fs.renameSync`; `readModeFlag` valida `lstatSync` (`<= 64` bytes) + `O_NOFOLLOW`. En Claude Code escribe en `ponytail-modes/<sha256(CLAUDE_PROJECT_DIR)>` (evita colisión entre repos distintos, pero sesiones paralelas en el mismo repo comparten flag) y en `.ponytail-active` compartido (para statusline y hosts sin proyecto).
* **Desactivación:** `/ponytail off` o mensaje exacto `stop ponytail` / `normal mode` (evita falsos positivos si aparece dentro de una frase) elimina el flag (`clearMode()`, o escribe `'off'` en Qoder).

### 2.7 Clasificación de pruebas (30 archivos: 27 `tests/*.test.js` + `tests/band.test.tsx` + 2 `pi-extension/test/*.test.js`)
* **Hooks, runtime y plataforma (4):** `hooks.test.js` (1,037 líneas), `hooks-windows.test.js`, `hook-stdin-utf8.test.js`, `cursor-hooks.test.js`.
* **Adaptadores multi-harness (10):** `opencode-plugin.test.js`, `hermes-plugin.test.js`, `qoder-plugin.test.js`, `gemini-extension.test.js`, `copilot-plugin.test.js`, `grok-plugin.test.js`, `kimi-plugin.test.js`, `openclaw-skills.test.js`, `pi-extension/test/extension.test.js`, `pi-extension/test/helpers.test.js`.
* **Mapa y activación (3):** `map.test.js`, `activation-map.test.js`, `commands.test.js`.
* **Band / Ledger de telemetría (6):** `band-ledger.test.js`, `band-import.test.js`, `band-import-forks.test.js`, `band-import-ledger-read.test.js`, `band-definition-search.test.js`, `band.test.tsx`.
* **Configuración, empaquetado y benchmarks (7):** `config-atomic-write.test.js`, `package.test.js`, `package-scripts.test.js`, `uninstall.test.js`, `behavior.test.js`, `correctness.test.js`, `loc.test.js`.
* **No cubierto por tests:** no ejecuta flujos reales end-to-end contra LLMs (`ponytail-review`, `ponytail-audit`, `ponytail-task-to-pr`), ni hay verificación en CI de `gh` GraphQL; `correctness.test.js` requiere `pandas` instalado en el entorno para su caso CSV.

### 2.8 Benchmarks agénticos (`benchmarks/results/2026-10-07-agentic.md`)
* **Metodología declarada:** 39 tareas (12 tickets en `full-stack-fastapi-template`, 18 tareas quirúrgicas con *hidden checks*, 6 mini-apps, 3 ejemplos) × 5 runs × 3 brazos (`no skill`, `Ponytail v4.13`, `Ponytail 5`) = 585 sesiones `claude -p` (Opus 5.5, Bash deshabilitado por diseño para medir generación sin depuración iterativa), en carpetas temporales aisladas sin `CLAUDE.md`.
* **Métricas y controles:** media geométrica de medianas por tarea con intervalo bootstrap 95%; juez ciego para completitud (`complete.py`) y respuestas (Sonnet 5.5); inyección de bugs mutados para medir calidad de tests generados (66% vs 46% detectados).
* **Limitaciones declaradas:** evaluado únicamente en Claude Code (Opus 5.5) sin Bash; en 21 tareas no hay *hidden checks* funcionales; la separación entre **pruebas ejecutadas en VM** (`272/275` + `30/30`) y **resultados declarados del benchmark** (`-53% LOC`, `-45% tokens`, `-26% costo`) se mantiene explícita.

### 2.9 Limitaciones y políticas fail-open
* **Fail-open deliberado:** `ponytail-map.js` (timeout 3 s), `ponytail-subagent.js` (vm timeout 100 ms + fallback 1,000 ms), `ponytail-mode-tracker.js` (fallback 1,000 ms), errores de escritura/lectura silenciosos para nunca bloquear la sesión del usuario.
* **Limitaciones estructurales:** mapa por regex (no AST); Cursor con `.cursor/rules/ponytail.mdc` activo bloquea cambios dinámicos de modo; sesiones concurrentes en el mismo repositorio comparten `projectStatePath` (*last write wins*); sin detección de deriva semántica entre código y specs/PRs externos.

---

### Ficha #3 — `affaan-m/everything-claude-code` (Segunda pasada estructural profunda)

* **Repositorio:** `https://github.com/affaan-m/everything-claude-code` (`ecc-universal` v2.2.3)
* **Commit SHA inspeccionado:** `4adeee6732a12d1540f49a4d50a38ce8c97f9a53`
* **Naturaleza:** Sistema operativo / *control-plane* multi-harness para agentes (`72` agentes en `agents/*.md`, `328` skills en `skills/*/SKILL.md`, `99` comandos en `commands/*.md`, CLI `scripts/ecc.js`, almacén de estado SQLite y hooks por ciclo de vida en `hooks/hooks.json`).

#### 3.1 Niveles de conocimiento observados

| Nivel | Hallazgos principales |
| :--- | :--- |
| **Declarado** | Se presenta como un harness completo con perfiles de hooks (`minimal`, `standard`, `strict`), memoria persistente entre sesiones y entre harnesses (*ECC Memory Vault* + *Continuous Learning*), subagentes especializados y evaluación dirigida por *evals* (`eval-harness` con métricas `pass@k` y `pass^k`). |
| **Implementado** | <ul><li>**Arquitectura de hooks y dispatchers (`hooks/hooks.json`):** intercepta 8 eventos del ciclo de vida mediante bootstraps y dispatchers consolidados (`session-start-bootstrap.js`, `plugin-hook-bootstrap.js`, `lifecycle-hook-bootstrap.js`, `run-with-flags.js`, `pre-bash-dispatcher.js`, `posttooluse-dispatcher.js`).</li><li>**Seguridad y bloqueos deterministas (`exitCode = 2`):** `run-with-flags.js` (`FAIL_CLOSED_ON_TRUNCATION_HOOKS`), `pre-bash-dispatcher.js`, `block-no-verify.js`, `config-protection.js`, `gateguard-fact-force.js` y `mcp-health-check.js`. Su efectividad final depende de que el harness huésped respete el contrato de hooks (`PreToolUse` y `exitCode = 2`).</li><li>**Tres mecanismos de memoria/contexto y un almacén operativo:** (1) *Continuous Learning v2* (`observe-runner.js` → `observe.sh`, `evaluate-session.js`); (2) *Session Persistence* (`session-end.js`, `pre-compact.js`); (3) *ECC Memory Vault* (`scripts/memory.js`, `scripts/lib/memory-vault.js`, `ecc-memory-mcp`); más (4) **SQLite State Store** (`scripts/lib/state-store/schema.js` validado con `Ajv`) para estado operativo estructurado.</li><li>**Motor de reglas local (`hookify-runtime.js`):** evalúa reglas Markdown locales en `vm.Script` con timeout de `25 ms` y etiqueta `[UNTRUSTED LOCAL RULE DATA]`.</li></ul> |
| **Demostrado** | Validación **incompleta** en esta VM (sin `npm install`, `ECC_TEST_JOBS=4 node tests/run-all.js`): de **62 archivos de prueba** descubiertos, **46 pasaron** y **16 fallaron** por ausencia de dependencias npm en `node_modules` (p. ej. `Cannot find module 'js-yaml'` en pruebas de `profile`/`sessions`/`work-items` y falta de `ajv` en `skills/module-governance.test.js`). En `skills/rails-security.test.js` pasaron `6` verificaciones y `1` se omitió por no tener Ruby/Rails/ActiveStorage. Además, `skills/eval-harness/` contiene únicamente `SKILL.md` (sin motor ejecutable de `/eval`). |
| **Inferido** | ECC construye una capa operativa robusta **alrededor** del agente (control de herramientas, resúmenes de sesión, *handoffs* en Markdown y estado operativo en SQLite), pero **no** indexa código fuente con AST ni verifica deriva semántica/estructural de símbolos como `new-personal-mcp`. Sus garantías de bloqueo combinan controles ejecutables en scripts con la obligación de que el harness aplique el contrato de hooks. |

#### 3.2 Frontera de responsabilidad

| Dimensión | Qué ocurre en `affaan-m/everything-claude-code` |
| :--- | :--- |
| **Responsabilidad interna** | Filtrado por perfil (`minimal`/`standard`/`strict`), detección de *raw passthrough* para evitar bloat en transcripciones (`plugin-hook-bootstrap.js`), bloqueos deterministas (`exitCode = 2`), CLI `ecc` (`24` comandos), validación JSON Schema (`Ajv`) del *SQLite state store* y almacenamiento acotado de *Memory Vault*. |
| **Responsabilidad delegada** | Al harness huésped: disparar los 8 eventos de `hooks.json`, pasar `transcript_path` / `tool_input`, aplicar `exitCode = 2` en `PreToolUse` y ejecutar agentes/skills/MCPs. Al modelo: ejecutar el protocolo `eval-harness` e invocar `ecc memory save/handoff/search`. |
| **Dependencias externas** | Node.js, dependencias npm (`js-yaml`, `ajv`, SQLite) tras `npm install`, `bash` para `observe.sh` y un harness compatible (Claude Code, OpenCode, Cursor, etc.). |
| **Supuestos operativos** | El proyecto permite escribir `.ecc/memory/` (protegido con `.gitignore` *fail-closed*) y expone `CLAUDE_PLUGIN_ROOT` / `CLAUDE_CONFIG_DIR` para resolver rutas del plugin. |
| **Límites de autonomía** | `evaluate-session.js` mantiene `stopNudgeOptIn = false` por defecto; `hookify-runtime.js` falla abierto (*fail-open*) en configuraciones inválidas y aísla reglas locales como datos no confiables (`[UNTRUSTED LOCAL RULE DATA]`). |

#### 3.3 Ciclo real de hooks y dispatchers

1. **Resolución y aislamiento de bootstrap:** `session-start-bootstrap.js` se extrajo de `node -e "..."` a un archivo independiente para evitar expansión de `!` en bash. `plugin-hook-bootstrap.js` lee `stdin` acotado (`ECC_HOOK_INPUT_MAX_BYTES`), detecta cuando un hook devuelve la entrada cruda sin cambios (`isRawPassthrough`) y emite `stdout` vacío para evitar ~`89%` de *bloat* en transcripciones.
2. **Gating y ciclo de vida (`run-with-flags.js` y `lifecycle-hook-bootstrap.js`):** verifican `isHookEnabled(hookId, { profiles })` (`minimal`, `standard`, `strict`), soportan `--dry-run`, rechazan *path traversal* fuera de `CLAUDE_PLUGIN_ROOT`, envuelven `Stop`/`SessionEnd` con timeout (`30 s` por defecto, máximo `300 s`) y drenan `stdout`/`stderr` antes de `process.exit()`.
3. **Consolidación por dispatcher:**
   * **`pre-bash-dispatcher.js` → `bash-hook-dispatcher.js`:** encadena `6` sub-hooks `PRE_BASH_HOOKS` (`block-no-verify`, `auto-tmux-dev`, `tmux-reminder`, `git-push-reminder`, `commit-quality`, `gateguard-fact-force`) y `4` `POST_BASH_HOOKS`.
   * **`posttooluse-dispatcher.js`:** consolida `PostToolUse` en dos entradas de `hooks.json`: `sync` (`8` hooks, entre ellos `hookify-runtime`, `design-quality-check`, `post-edit-accumulator`, `governance-capture`, `ecc-metrics-bridge`, `ecc-context-monitor`) y `async` (`4` hooks: `post:bash:dispatcher`, `quality-gate`, `observe:continuous-learning`, `skill:track`).

#### 3.4 Tres mecanismos de memoria/contexto y almacén estructurado SQLite

| Capa | Mecanismo e implementación | Qué conserva y garantías |
| :--- | :--- | :--- |
| **Continuous Learning v2** | `observe-runner.js` → `skills/continuous-learning-v2/hooks/observe.sh` (`PreToolUse`/`PostToolUse`, timeout `9 s`, guarda *path-traversal*) + `evaluate-session.js` (`Stop`). | Señales de uso de herramientas por proyecto para extraer patrones reutilizables. Evita auto-observar sesiones automatizadas; `stopNudgeOptIn = false` por defecto. |
| **Session Persistence** | `session-start-bootstrap.js`, `pre-compact.js`, `session-end.js` (`Stop`/`SessionEnd`). | Lee el JSONL de `transcript_path`, extrae mensajes de usuario, herramientas usadas y archivos modificados (`Edit`/`Write`), y persiste resúmenes con marcadores `<!-- ECC:SUMMARY:START/END -->`. |
| **ECC Memory Vault** | `scripts/memory.js`, `scripts/lib/memory-vault.js`, `ecc-memory-mcp`. | Documentos Markdown `ecc.memory.v1` en `.ecc/memory/{project,team,user}` (`init`, `save`, `handoff`, `search`, `read`, `doctor`). Impone `.gitignore` *fail-closed* (`*\n!.gitignore\n`), `assertWithinTrustedRoot`, detección de secretos (`findPotentialSecrets`) y límites (`MAX_FILES = 5000`, `MAX_SCAN_BYTES = 16 MiB`). |
| **SQLite State Store** | `scripts/lib/state-store/{schema,migrations,queries,file-lock}.js` + `schemas/state-store.schema.json`. | Persistencia estructurada consultada por `ecc status`, `ecc sessions` y `ecc work-items`. Valida con `Ajv` 7 entidades (`session`, `skillRun`, `skillVersion`, `decision`, `installState`, `governanceEvent`, `workItem`) con bloqueo por archivo (`file-lock.js`). |

#### 3.5 Mecanismos de seguridad y condiciones de bloqueo (`exitCode = 2`)

* **Truncamiento de entrada (*fail-closed* selectivo):** `run-with-flags.js` bloquea con `exitCode = 2` si `stdin` supera `ECC_HOOK_INPUT_MAX_BYTES` en `FAIL_CLOSED_ON_TRUNCATION_HOOKS` (`pre:bash:gateguard-fact-force`, `pre:powershell:gateguard-fact-force`, `pre:edit-write:gateguard-fact-force`, `pre:mcp-health-check`, salvo desactivación explícita). `pre-bash-dispatcher.js` también bloquea con `exitCode = 2` si `stdin` llega truncado o si ocurre una excepción no controlada.
* **`block-no-verify.js`:** bloquea (`exitCode = 2`) bypasses de hooks Git (`--no-verify`, `-c core.hooksPath=`, `include.path`, `includeIf.*.path`), incluyendo un analizador estático de `echo`/`printf`/heredocs canalizados a `sh`. Documenta explícitamente sus límites: no bloquea bypasses construidos en tiempo de ejecución (variables, `base64 -d`, `rev`).
* **`config-protection.js`:** bloquea (`exitCode = 2`) la edición de archivos existentes de configuración/ignore de `ESLint`, `Prettier`, `Biome`, `Ruff`, `Stylelint` y `Markdownlint` (permite creación inicial; excluye intencionalmente `pyproject.toml`).
* **`gateguard-fact-force.js`:** exige evidencia previa en el turno (lecturas/búsquedas o plan de *rollback* para comandos destructivos) antes de permitir edición o ejecución.
* **`mcp-health-check.js`:** sondea endpoints MCP en `PreToolUse` (tratando respuestas HTTP enrutadas como `401`/`403`/`404`/`406` como alcanzables) y gestiona backoff/reconexión en `PostToolUseFailure` persistiendo estado en `mcp-health-cache.json`.

#### 3.6 Coordinación de agentes, skills y comandos + Sistema de evals

* **Artefactos declarativos vs. runtime:** los `72` agentes, `328` skills y `99` comandos son definiciones Markdown interpretadas por el harness; ECC añade soporte operativo mediante `ecc` CLI (`24` comandos primarios en `scripts/ecc.js`), `hookify-runtime.js` (reglas locales Markdown con `REGEX_TIMEOUT_MS = 25` en `vm.Script`) y `skill-run-tracker.js` (telemetría en `~/.claude/state/skill-runs.jsonl`, donde el propio código comenta que la herramienta `Skill` no tiene un campo canónico único en el repositorio).
* **`eval-harness`:** `skills/eval-harness/` contiene exclusivamente `SKILL.md` (y no existe `commands/eval.md` en el snapshot). El flujo `/eval define|check|report` y las métricas `pass@k` / `pass^k` son una **guía de proceso para el agente**, no un runner automatizado ejecutable.

---

### Ficha #4 — `unclebob/ub-mode` (Investigación estructural completa)

* **Repositorio:** `https://github.com/unclebob/ub-mode`
* **Commit SHA inspeccionado:** `3da62bf3fcfd2034de41f30d920d2739e566171f`
* **Naturaleza:** Skill declarativa minimalista (`3` archivos en todo el repositorio: `SKILL.md` de `153` líneas, `README.md` de `21` líneas y `LICENSE`), derivada de reglas de `@poteto` y emparejada con herramientas deterministas externas (*companion tool repositories*).

#### 4.1 Niveles de conocimiento observados

| Nivel | Hallazgos principales |
| :--- | :--- |
| **Declarado** | Se presenta como una skill que impone disciplina de ingeniería de software en tres fases (`First Make it Work`, `Then Make it Right`, `Follow Practice`) apoyándose en *quality gates* deterministas externos: `crapper` (`CRAP < 10`), `dryer` (duplicación `< 0.8`), `mutator` (mutación y código muerto) y `uml-viewer`. |
| **Implementado** | Dentro de `unclebob/ub-mode` **no existe código ejecutable, scripts, hooks, MCP ni suite de pruebas**. Toda la implementación del repositorio consiste en el contrato metodológico en `SKILL.md` (`Laziness Protocol`, `Foundational Thinking`, `TDD`, `Redesign From First Principles`, `Attack the Premise`, `Subtract Before You Add`, `Outcome-Oriented Execution`, `Build the Lever`, `Architecture`, `Fix Root Causes`, `Sequence work into verifiable units`, `Test Behavior, Not Implementation`, invocación de `crapper`/`dryer`/`mutator`, `Refactoring` y `Practice`). |
| **Demostrado** | Se verificó directamente que `ub-mode` contiene solo `LICENSE`, `README.md` y `SKILL.md` (sin tests propios). También se verificó mediante `git ls-remote --heads` que los 4 repositorios compañeros citados existen en GitHub (`unclebob/crapper` `7222b2b8e22a2850c3b31764850edc28087d06ad`, `unclebob/dryer` `4cef42357f823854e74c49f44ef46ba46182e34c`, `unclebob/mutator` `811859050338b383850a5a38e740b211b78bc3e8`, `unclebob/uml-viewer` `ad6c36d964ef4dab07623ab98122d72010ecb5a6`). No se ejecutaron esas 4 herramientas externas en esta pasada. |
| **Inferido** | `ub-mode` representa el extremo opuesto a `everything-claude-code`: **separa por completo la capa de principios/criterios (Markdown puro) de la capa de verificación determinista (CLIs externos)**. Esta separación evita acoplar la metodología a un harness específico, pero implica que sin instalar y ejecutar las herramientas compañeras (`crapper`, `dryer`, `mutator`), los umbrales (`CRAP < 10`, similitud `>= 0.8`, mutantes sobrevivientes) quedan únicamente como disciplina voluntaria del agente. |

#### 4.2 Frontera de responsabilidad

| Dimensión | Qué ocurre en `unclebob/ub-mode` |
| :--- | :--- |
| **Responsabilidad interna** | Definir en `SKILL.md` el flujo de 3 fases, los invariantes de diseño (*Separate Before Serializing Shared State*, *Boundary Discipline*, *Fix Root Causes*, *Make Operations Idempotent*) y los umbrales numéricos que el agente debe exigir. |
| **Responsabilidad delegada** | Al agente/harness: interpretar `/ub-mode`, ejecutar `crapper`, `dryer` y `mutator` en consola, mantener el *log* de acciones y proteger la ventana de contexto (*Guard the Context Window*). A los repositorios compañeros: realizar el análisis determinista de complejidad, cobertura, duplicación y mutación. |
| **Dependencias externas** | Harness compatible con `SKILL.md` y los 4 binarios/repositorios compañeros (`unclebob/crapper`, `unclebob/dryer`, `unclebob/mutator`, `unclebob/uml-viewer`) si se quieren hacer cumplir los *gates* de forma automática. |
| **Supuestos operativos** | El agente tiene acceso a shell para correr tests y herramientas de análisis, y el proyecto objetivo es compatible con los lenguajes soportados por `crapper`/`dryer`/`mutator`. |
| **Límites de autonomía** | Totalmente guiado por instrucciones en `SKILL.md`: no hay hooks bloqueantes (`PreToolUse`) ni *state store* propio; el control de calidad depende de que el agente ejecute los *gates* y respete el criterio de no hacer *commit* sin verificación. |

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
| **Memoria de *handoff* entre harnesses vs. Conocimiento AST verificable** | `affaan-m/everything-claude-code` (`ECC Memory Vault`) | **Complementarios:** `ECC Memory Vault` (`ecc.memory.v1`) resuelve continuidad operativa y *handoffs* entre harnesses; `new-personal-mcp` resuelve verdad estructural verificable del código (`events.jsonl`, `knowledge.db`, `symbol_identity`, *staleness*). |
| **Fail-closed selectivo por riesgo + perfiles de ejecución** | `affaan-m/everything-claude-code` (`run-with-flags.js`) | **Patrón útil de referencia:** distingue acciones críticas donde truncar/fallar debe bloquear (*fail-closed* en `GATEGUARD_HOOKS` / `mcp-health-check`) de heurísticas auxiliares, análogo a nuestra política estricta de rutas seguras y `ast_scan_truncated`. |
| **Separación estricta entre metodología (`SKILL.md`) y *quality gates* deterministas externos** | `unclebob/ub-mode` (`SKILL.md` + `crapper`/`dryer`/`mutator`) | **Muy alineado con nuestra arquitectura:** confirma que las reglas de razonamiento del agente deben vivir separadas de las herramientas deterministas que miden y verifican hechos del código (`new-personal-mcp` en AST/procedencia/deriva; `crapper`/`dryer`/`mutator` en complejidad/duplicación/mutación). |
