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

## 3. Ficha #3 — `affaan-m/everything-claude-code` (Segunda pasada estructural profunda)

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

## 4. Ficha #4 — `unclebob/ub-mode` y ecosistema compañero (Segunda pasada estructural profunda)

* **Repositorio principal:** `https://github.com/unclebob/ub-mode` (`3da62bf3fcfd2034de41f30d920d2739e566171f`)
* **Repositorios compañeros inspeccionados:**
  * `unclebob/crapper` (`fdd0c01387e4211c74b23c2cdd11c06d90883838`)
  * `unclebob/dryer` (`ad371d460854b937039410d2c3889a4da94a753a`)
  * `unclebob/mutator` (`264dc965fa79b60942018143e7e323b517635a69`)
  * `unclebob/uml-viewer` (`ad6c36d964ef4dab07623ab98122d72010ecb5a6`)
* **Naturaleza:** Separación radical entre una **skill declarativa minimalista** (`ub-mode`: `3` archivos, sin código ejecutable) y una **cadena de herramientas deterministas** en Python y Clojure que emiten e integran métricas EDN bajo `.metrics/`.

#### 4.1 Niveles de conocimiento observados

| Nivel | Hallazgos principales |
| :--- | :--- |
| **Declarado** | `ub-mode` impone disciplina de ingeniería en tres fases (`First Make it Work`, `Then Make it Right`, `Follow Practice`) apoyándose en 4 herramientas externas: `crapper` (`CRAP < 10`), `dryer` (criterio metodológico: eliminar duplicaciones con similitud `>= 0.8`), `mutator` (cubrir lo no cubierto, matar mutantes sobrevivientes; junto con la instrucción propia de `ub-mode` de eliminar código muerto) y `uml-viewer`. |
| **Implementado** | <ul><li>**`ub-mode` (`SKILL.md`):** contrato puramente metodológico sin código, hooks ni tests; la regla *"Delete dead code"* vive únicamente como instrucción de la skill.</li><li>**`crapper`, `dryer` y `mutator` (Python):** analizadores AST basados en `tree-sitter` (y lector Clojure) que escriben snapshots en formato EDN bajo `.metrics/crap.edn`, `.metrics/dry.edn` y `.metrics/mutate/<ns>.edn`. `mutator` ejecuta pruebas de mutación; no implementa un detector independiente de código muerto.</li><li>**Umbral de Dryer:** `ub-mode/SKILL.md` solicita eliminar duplicaciones con similitud `>= 0.8` (criterio metodológico), mientras `dryer/src/dryer/cli.py` utiliza `--threshold 0.82` como valor predeterminado configurable.</li><li>**`uml-viewer` (Clojure + Quil/JVM):** en código inspeccionado (`overlay.clj`, `deps.edn`, `.grok/rules/uml-viewer.md`), integra los snapshots de `.metrics/` y expone buzones EDN (`.uml-viewer/to-agent.edn` y `to-viewer.edn`) para coordinarse con un agente en `tmux`.</li></ul> |
| **Demostrado** | Se verificó la estructura completa de los 5 repositorios. Al ejecutar `PYTHONPATH=src pytest -q` en esta VM (sin instalar las dependencias de `pyproject.toml`), los conteos y causas exactas de fallo fueron: **`crapper`** (`162 passed, 64 failed`: `63` por `ModuleNotFoundError: No module named 'tree_sitter_language_pack'` y `1` por `FileNotFoundError` de `/tmp/research/crapper/uml`); **`dryer`** (`54 passed, 50 failed`: `50` por `ModuleNotFoundError: No module named 'tree_sitter_language_pack'`); **`mutator`** (`86 passed, 53 failed, 1 skipped`: `53` por `ModuleNotFoundError: No module named 'tree_sitter_language_pack'`). Estos fallos corresponden a dependencias/archivos de entorno ausentes en esta ejecución y no a defectos confirmados. No se ejecutó `uml-viewer` (JVM/Quil/Clojure CLI), por lo que su flujo integral no está validado en ejecución. |
| **Inferido** | La arquitectura diseñada para el ecosistema apunta a un **pipeline acoplado por archivos EDN (`.metrics/`)** donde los analizadores deterministas producen métricas verificables por función/namespace y `uml-viewer` las proyecta sobre el grafo arquitectónico para retroalimentar al agente. |

#### 4.2 Frontera de responsabilidad

| Dimensión | Qué ocurre en el ecosistema `ub-mode` |
| :--- | :--- |
| **Responsabilidad interna (`ub-mode`)** | Definir en `SKILL.md` el flujo de 3 fases, invariantes de diseño (*Boundary Discipline*, *Fix Root Causes*, *Make Operations Idempotent*, *Separate Before Serializing Shared State*), la instrucción de eliminar código muerto y los umbrales objetivo (`>= 0.8` en duplicación). |
| **Responsabilidad delegada** | A `crapper`/`dryer`/`mutator`: medir complejidad, cobertura, duplicación y supervivencia de mutantes de forma determinista y escribir `.metrics/*.edn`. A `uml-viewer`: generar el IR (`policy.edn`), renderizar métricas y gestionar buzones EDN hacia/desde el agente. Al harness/agente: ejecutar las herramientas en shell y respetar los criterios de `SKILL.md`. |
| **Dependencias externas** | Python + `tree-sitter` / `tree_sitter_language_pack` y entornos de pruebas de cada lenguaje para `crapper`/`dryer`/`mutator`; Clojure CLI, Java 21+, Quil y `tmux` (para el flujo con agente acompañante) en `uml-viewer`. |
| **Supuestos operativos** | El proyecto objetivo dispone de suite de pruebas y reporte de cobertura compatible (Cloverage, LCOV, JaCoCo, Go o Swift) y permite escribir en `.metrics/` y `target/mutation-workers/`. |
| **Límites de autonomía** | `ub-mode` no tiene hooks bloqueantes (`PreToolUse`). La ejecución de los *gates* depende del agente o de flujos disparados desde `uml-viewer` (`.uml-viewer/to-agent.edn`). |

#### 4.3 `crapper` — Complejidad ciclomática, cobertura y puntuación CRAP

* **Extracción y CC (`src/crapper/languages/*.py`):** usa `tree-sitter` (y parser Clojure) para extraer funciones/métodos por lenguaje (Clojure, Java, Go, TypeScript/JS, Rust, Python, Swift) y contar puntos de decisión estructurales (p. ej. en `python.py`: `if_statement`, `elif_clause`, `for_statement`, `while_statement`, `except_clause`, `conditional_expression`, `case_clause`, `if_clause` y operadores `and`/`or`).
* **Cobertura (`src/crapper/coverage.py`):** ingiere reportes de Cloverage, LCOV (`BRDA` por ramas con respaldo a `DA` por líneas), JaCoCo (instrucciones), Go y Swift. Si una función no aparece en el reporte (y no se pasó `--no-coverage`), recibe `0.0%` en lugar de `N/A` para no quedar oculta al final del ranking.
* **Fórmula y salida (`crap.py`, `metrics.py`):** calcula `CRAP = CC² × (1 − coverage/100)³ + CC` y emite `.metrics/crap.edn` (`{:entries [{:name ..., :namespace ..., :complexity ..., :coverage ..., :crap ...}]}`).

#### 4.4 `dryer` — Normalización AST, fingerprints y similitud Jaccard

* **Normalización (`src/dryer/astnorm.py`, `clojure_read.py`):** recorre el árbol `tree-sitter` conservando nombres en posición de llamada, operadores y el tipo construido por `new`, mientras sustituye identificadores locales, nombres de campo, tipos en argumentos y literales por marcadores genéricos, y omite comentarios (`_SKIP`).
* **Fingerprints y similitud (`src/dryer/shape.py`, `scan.py`):** representa cada subárbol normalizado como cadena estilo Clojure `pr-str` (`fingerprints`), filtra candidatos (`min_lines = 4`, `min_nodes = 20`) y compara únicamente pares del mismo lenguaje mediante similitud Jaccard (`|A ∩ B| / |A ∪ B|`).
* **Umbral y salida (`cli.py`):** `dryer` utiliza `--threshold 0.82` como valor predeterminado configurable, mientras que `ub-mode/SKILL.md` fija como criterio metodológico eliminar duplicaciones con similitud `>= 0.8`. Emite `.metrics/dry.edn`.

#### 4.5 `mutator` — Sitios AST, aislamiento en overlays y criterio de supervivencia

* **Operadores (`src/mutator/sites.py`):** identifica sitios AST para operadores binarios (`_BINARY`: aritméticos, relacionales, `&&`/`||`, `and`/`or`, `??` → `||`), unarios (`_UNARY_PARENTS`), booleanos (`_BOOLEANS`), literales numéricos (`_NUMBERS`), cabezas Clojure (`_CLOJURE_HEAD`), `?.` → `.` en TypeScript y negación de condiciones `!()` en Swift. Realiza exclusivamente pruebas de mutación (detectando mutantes sobrevivientes y sitios sin cobertura; *"Delete dead code"* es una instrucción de `ub-mode/SKILL.md`, no una función de `mutator`).
* **Selección incremental y cobertura (`engine.py`):** solo muta sitios cubiertos por cobertura (salvo `--ignore-coverage`) y compara el *digest* de cada función contra `.metrics/mutate/<ns>.edn` para reutilizar (`_carry_forward`) mutantes ya `killed` si la función no cambió.
* **Aislamiento y clasificación (`workers.py`):** crea directorios de trabajo paralelos con **symlink overlays** bajo `target/mutation-workers/run-<uuid>` (omitiendo `target`, `.git`, `.metrics`, etc. vía `SKIP_LINK`), coloca una copia privada del archivo mutado y limpia `__pycache__/*.pyc` (`_drop_bytecode`). Primero valida la suite sin mutar (`_probe_worker`); luego ejecuta cada mutante con timeout y clasifica `killed` si `timed_out` o `code != 0`, y `survived` si la suite termina con `0` (o si los bytes originales cambiaron).

#### 4.6 `uml-viewer` — Integración de métricas y comunicación por buzones (implementación inspeccionada)

* **Integración (`src/uml_viewer/application/overlay.clj`):** en el código inspeccionado, esta aplicación Clojure/Quil (`deps.edn`) genera una representación intermedia (`clj -M:ir` desde `policy.edn`) y carga `.metrics/crap.edn`, `.metrics/dry.edn` y `.metrics/mutate/*.edn`, asociándolos por `:namespace` y por id de función (`defn/<name>` / `defn-/<name>`). Según `.grok/rules/uml-viewer.md`, las clases sin datos de CRAP o mutación se marcan en rojo.
* **Interacción con agente en `tmux`:** la configuración y reglas inspeccionadas describen colas de mensajes EDN (`.uml-viewer/to-agent.edn` y `.uml-viewer/to-viewer.edn`) para enviar órdenes desde la UI (p. ej. `:refresh-crap`, `:refresh-mutate`, `:omit`, `:quit-for-restart`) hacia un agente Grok acompañante en `tmux`. Este flujo no fue ejecutado ni validado en runtime en esta investigación.

---

## 5. Ficha #5 — `multica-ai/andrej-karpathy-skills` (antes `forrestchang/andrej-karpathy-skills`, investigación cerrada)

* **Repositorio:** `https://github.com/multica-ai/andrej-karpathy-skills` (referencia histórica: `forrestchang/andrej-karpathy-skills`)
* **Autoría:** Proyecto comunitario creado por `forrestchang`, inspirado en observaciones públicas de Andrej Karpathy (no desarrollado por Andrej Karpathy).
* **Commit SHA inspeccionado:** `2c606141936f1eeef17fa3043a72095b4765b9c2`
* **Naturaleza:** Paquete declarativo con integraciones documentadas para **Claude Code y Cursor** (`9` archivos de documentación/configuración, sin código ejecutable ni tests) que traduce observaciones de Andrej Karpathy sobre fallos comunes de LLMs en 4 reglas de comportamiento para agentes de programación.

#### 5.1 Niveles de conocimiento observados

| Nivel | Hallazgos principales |
| :--- | :--- |
| **Declarado** | Se presenta como un conjunto de directrices conductuales (`CLAUDE.md`, skill `karpathy-guidelines` y regla Cursor `.mdc`) para reducir asunciones silenciosas, sobreingeniería, ediciones fuera de alcance y criterios de éxito vagos mediante cuatro principios: *Think Before Coding*, *Simplicity First*, *Surgical Changes* y *Goal-Driven Execution*. |
| **Implementado** | <ul><li>**Núcleo normativo en 3 copias sincronizadas manualmente:** `CLAUDE.md` (`66` líneas), `skills/karpathy-guidelines/SKILL.md` (`68` líneas, expuesto vía `.claude-plugin/plugin.json` y `marketplace.json`) y `.cursor/rules/karpathy-guidelines.mdc` (`71` líneas con `alwaysApply: true`). `CURSOR.md` advierte explícitamente que los contribuyentes deben mantener las 3 copias sincronizadas.</li><li>**Material pedagógico:** `EXAMPLES.md` (`523` líneas) contrasta anti-patrones vs. respuestas esperadas para cada principio; `README.md` y `README.zh.md` documentan instalación y motivación.</li><li>**Ausencia de ejecución:** no existen scripts, hooks (`PreToolUse`/`PostToolUse`), analizadores de diff, herramientas MCP ni suite de pruebas o evaluaciones.</li></ul> |
| **Demostrado** | Se inspeccionó el contenido completo del repositorio en el commit `2c606141936f1eeef17fa3043a72095b4765b9c2`. Quedó verificado que el repositorio no contiene código ejecutable ni tests automatizados, y que no incluye benchmarks o métricas empíricas que demuestren reducción de errores en diffs reales. |
| **Inferido** | A diferencia de `everything-claude-code` (hooks con `exitCode = 2`) o `ub-mode` (que delega en `crapper`/`dryer`/`mutator`), este repositorio **no implementa mecanismos deterministas de *enforcement*; el cumplimiento efectivo depende de que el harness cargue las instrucciones y de que el modelo las respete**. Su valor técnico radica en la **precisión operativa de sus restricciones negativas** y en actuar antes de la acción del agente para reducir errores de razonamiento, sin descubrir hechos del código ni verificar resultados. |

#### 5.2 Frontera de responsabilidad

| Dimensión | Qué ocurre en `multica-ai/andrej-karpathy-skills` |
| :--- | :--- |
| **Responsabilidad interna** | Formular las 4 reglas en prosa compacta y ejemplos contrastivos (`EXAMPLES.md`), más los metadatos de distribución para Claude Code (`.claude-plugin/`) y Cursor (`.cursor/rules/`). |
| **Responsabilidad delegada** | Al harness huésped (Claude Code o Cursor): cargar `CLAUDE.md`, la skill o la regla `.mdc` (`alwaysApply: true`) en el contexto del agente. Al modelo: detenerse cuando hay ambigüedad, limitar el diff a lo pedido y ejecutar el bucle plan → verificación. |
| **Dependencias externas** | Harness compatible con `CLAUDE.md`, `SKILL.md` (Claude Code plugin) o `.cursor/rules/*.mdc` (Cursor); entorno de pruebas del proyecto objetivo para validar el principio 4 (*Goal-Driven Execution*). |
| **Supuestos operativos** | El modelo atiende y prioriza las instrucciones del sistema/reglas durante toda la sesión sin degradación por tamaño de contexto, y existen pruebas o checks en el proyecto para verificar los criterios de éxito. |
| **Límites de autonomía** | Sin mecanismos deterministas de bloqueo ni verificación: el repositorio no impide ediciones colaterales, sobreingeniería ni suposiciones silenciosas si el harness no carga la regla o el modelo no la respeta. |

#### 5.3 Cómo convierte principios de razonamiento en restricciones operativas

1. **Parada explícita ante ambigüedad (*Think Before Coding*):** prohíbe elegir una interpretación en silencio (`"don't pick silently"`) y exige enumerar suposiciones, alternativas y compromisos antes de editar.
2. **Restricciones negativas contra sobreingeniería (*Simplicity First*):** veta explícitamente abstracciones de un solo uso, configurabilidad no pedida y manejo de errores para escenarios imposibles, con heurística de revisión (*"Would a senior engineer say this is overcomplicated?"*).
3. **Trazabilidad del diff y política de código muerto (*Surgical Changes*):** fija la prueba `"Every changed line should trace directly to the user's request"` y separa dos casos: eliminar huérfanos introducidos por el propio cambio, pero **mencionar sin borrar** el código muerto preexistente.
4. **Criterios verificables (*Goal-Driven Execution*):** exige transformar verbos ambiguos (*"make it work"*) en objetivos comprobables (`[Step] → verify: [check]`) antes de iterar.

---

## 6. Ficha #6 — `ayghri/i-have-adhd` (Investigación estructural profunda)

* **Repositorio:** `https://github.com/ayghri/i-have-adhd`
* **Commit SHA inspeccionado:** `658a9d0ff51e087300d864d8fa3569426337f997`
* **Naturaleza:** Skill de estilo de salida y control de interacción para lectores con TDAH (`skills/i-have-adhd/SKILL.md`), empaquetada con hooks `SessionStart` (*always-on* opt-in), plugins/adaptadores para múltiples harnesses (Claude Code, Codex, Copilot, OpenCode, Cursor, Pi, Devin, Gemini, Kimi, Qwen), un harness de evaluación ejecutable con juez ciego (`evals/` + `scripts/`) y `8` archivos de pruebas en `tests/`.

#### 6.1 Niveles de conocimiento observados

| Nivel | Hallazgos principales |
| :--- | :--- |
| **Declarado** | Se presenta como una skill persistente de sesión (`/i-have-adhd`, desactivable con `"stop adhd mode"`) que moldea la salida para que un lector con TDAH pueda actuar sobre ella sin perder contexto ni saturarse, respaldada por evaluaciones pareadas con juez ciego y pruebas automatizadas. |
| **Implementado** | <ul><li>**Contrato de presentación (`skills/i-have-adhd/SKILL.md`, `143` líneas):** 10 reglas de formato/interacción (*Lead with the next action*, *Number multi-step tasks*, *End with one concrete next action*, *Suppress tangents*, *Restate state every turn*, *Give specific time estimates*, *Make completed work visible*, *Matter-of-fact tone for errors*, *Cap lists to 5 items* separando presentación de retención interna, y *No preamble, no recap, no closing pleasantries*), `6` reglas de escape (*When to break the rules*, priorizando seguridad y el *system prompt* del harness) y un *Pre-send check* de 5 puntos.</li><li>**Inyección *always-on* (`hooks/hooks.json`, `hooks/always-on.mjs`):** hook `SessionStart` (`startup\|resume\|clear\|compact`) que busca `.i-have-adhd-always` en el directorio de configuración del cliente y, si existe, inyecta el cuerpo de `SKILL.md` (texto plano para Claude/Codex, JSON `{ additionalContext }` para Copilot); siempre sale con `0` (*fail-open*) para no bloquear el arranque.</li><li>**Plugins y adaptadores:** `.opencode/plugins/i-have-adhd.mjs` (registra skill, comando y hook `context` sobre `event.system`), `extensions/i-have-adhd.ts` (Pi), `com.github.copilot/`, `.cursor/skills/`, `.codex-plugin/`, `.devin-plugin/`, `gemini-extension.json`, `kimi.plugin.json`, `qwen-extension.json`.</li><li>**Harness de evaluación (`scripts/run_evals.py`, `scripts/judge.py`, `scripts/run_scenario_eval.py`):** ejecuta `14` casos (`evals/cases.jsonl`) × `3` ensayos con juez LLM ciego (`grader_rubric` recorta la sección de *release gate* para no filtrar nombres de condiciones) y valida escenarios multi-turno (`evals/scenarios/persistence-topic-switch-stop/`).</li></ul> |
| **Demostrado** | <ul><li>**Ejecución local reportada (no validación independiente ni CI de `new-personal-mcp`):** al ejecutar manualmente `pytest -q /tmp/research/i-have-adhd/tests` en esta VM se obtuvieron **`107 passed, 123 subtests passed in 4.46s`**. Estas pruebas verifican el software del repositorio (hooks `always-on`, plugins OpenCode/Copilot, scripts de evals/juez y consistencia documental), no demuestran que el estilo mejore de forma general la calidad de las respuestas; además, la CI de `new-personal-mcp` valida únicamente el código Rust propio y no ejecuta esta suite externa.</li><li>**Resultados declarados por el autor (`evals/RESULTS.md`, `claude-opus-4-8`, `84` filas):** el puntaje ponderado subió de `4.045` (baseline) a `4.473` (`+0.427`) y ganó `10` de `14` casos (`7` → `3` hallazgos bloqueantes), pero **el *release gate* FALLÓ (`FAILED`)** por mantener `3` *blocking findings* (incluyendo `agent-owned-edit`, imposible de pasar por `--tools ""`, y una regresión de `-0.63` en `partial-success`). **Limitación clave de la evaluación:** todas las respuestas y juicios corresponden a un único modelo y a su misma familia como juez (*same model and runner*), y el propio autor señala que un evaluador de otro modelo sería un control adicional necesario; por ello, el resultado no es automáticamente generalizable a todos los modelos ni harnesses.</li></ul> |
| **Inferido** | `i-have-adhd` aporta dos lecciones clave para `new-personal-mcp`: (1) **separar presentación acotada de retención completa** (*Regla 9*: limitar lo visible sin truncar el análisis ni el almacenamiento interno), y (2) **un riesgo epistemológico plausible**: los resultados sugieren que exigir una estructura «causa → solución» (*Regla 8*) puede presionar al modelo a afirmar causas no respaldadas por la evidencia; la regresión observada en `partial-success` es consistente con esa hipótesis, pero tres ensayos no permiten considerarla confirmada. Además, demuestra cómo construir un harness de *evals* con juez ciego y *release gates* honestos que reportan sus propios fallos. |

#### 6.2 Frontera de responsabilidad

| Dimensión | Qué ocurre en `ayghri/i-have-adhd` |
| :--- | :--- |
| **Responsabilidad interna** | Definir las 10 reglas de presentación y 6 excepciones, proveer scripts/plugins de inyección `SessionStart` / `context` (`always-on.mjs`, `.opencode/plugins/`), mantener `107` tests unitarios/integración y el runner/juez ciego de `evals/`. |
| **Responsabilidad delegada** | Al harness huésped: ejecutar `SessionStart` o el plugin correspondiente e inyectar el texto en el contexto del modelo. Al modelo: aplicar las reglas de formato en cada turno, recordar el estado entre turnos y respetar las excepciones de seguridad/ambigüedad. |
| **Dependencias externas** | Node.js (para `always-on.mjs` y plugin OpenCode) o `sh`/`pwsh` de respaldo; Python 3 + `pytest` para tests; CLI de LLM (p. ej. Claude Code) para correr `scripts/run_evals.py` / `judge.py`. |
| **Supuestos operativos** | Para el modo *always-on*, el usuario creó el archivo bandera `.i-have-adhd-always`; el modelo respeta las reglas de escape cuando una regla de brevedad/formato entra en conflicto con el *system prompt* o la falta de evidencia. |
| **Límites de autonomía** | El hook `SessionStart` es estrictamente *fail-open* (`exit 0`) y no bloquea herramientas; la adherencia al formato y a no fabricar causas sin evidencia sigue dependiendo del modelo en tiempo de inferencia. |

---

## 7. Evaluación frente a `new-personal-mcp` (sin comparación directa de rendimiento)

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
| **No desambiguar en silencio + reportar código muerto sin borrarlo** | `multica-ai/andrej-karpathy-skills` (`Think Before Coding`, `Surgical Changes`) | **Capa complementaria (pre-acción vs. verificación):** no intenta descubrir hechos del código ni verificar resultados, sino reducir errores de razonamiento antes de que el agente actúe. `new-personal-mcp` traslada estos principios a estados y datos verificables (`hypothesis_pending`, ambigüedad explícita en resolución estática y trazabilidad de evidencia). |
| **Separar presentación acotada de retención completa + evitar fabricación causal** | `ayghri/i-have-adhd` (`SKILL.md` Regla 9, `evals/RESULTS.md` `partial-success`) | **Muy relevante para respuestas MCP y Etapa 2B:** respalda devolver vistas paginadas/acotadas sin recortar el índice interno; además, los resultados sugieren un riesgo epistemológico consistente con `partial-success`: exigir «causa → solución» sin evidencia suficiente puede presionar al modelo a afirmar causas no respaldadas (justificando `hypothesis_pending` / `unknown` en `new-personal-mcp`, aunque 3 ensayos no lo confirman de forma definitiva). |
| **Harness de *evals* con juez ciego y *release gate* estricto** | `ayghri/i-have-adhd` (`scripts/judge.py`, `evals/RESULTS.md`) | **Patrón de validación adoptable para el MCP:** aislar al evaluador de nombres de condiciones (*blinding* en `grader_rubric`) y publicar fallos de *gate* sin maquillarlos. |
