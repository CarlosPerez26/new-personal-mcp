# `new-personal-mcp` — Modelo Conceptual y Capacidades

**Objetivo:** Plataforma general de ingeniería inversa asistida por IA para **investigar, documentar, comparar y reconstruir** sistemas de software con evidencia verificable.

---

## 1. Niveles de Rigor
1. **Nivel 1 · Observación:** extracción de evidencia directa del repositorio (código, AST, configuración, dependencias, tests, historial Git).
2. **Nivel 2 · Comprensión:** reconstrucción del sistema (actores, capacidades, funciones, datos, contratos, invariantes, relaciones, flujos, máquinas de estados).
3. **Nivel 3 · Abstracción:** conocimiento independiente de la implementación (patrones, decisiones, *trade-offs*, especificaciones lógicas y huella del lenguaje).

Regla transversal: nunca mezclar lo que el código *efectivamente hace*, lo que el autor *aparentemente pretendía* y lo que *debería hacer* según buenas prácticas.

---

## 2. Radiografía de Dominio y Ejecución
Modelo de conocimiento común; cualquier dimensión que no aplique al tipo de proyecto debe marcarse explícitamente como `not_applicable`, `not_found`, `unknown` o `not_investigated` (nunca rellenar con suposiciones).

1. **Actores clave (`actors`):** quienes interactúan con el sistema (usuarios, agentes, servicios, cron, operadores), sus permisos y fronteras de confianza.
2. **Capacidades y funciones (`capabilities` y `functions`):** distinguir **capacidades de dominio/negocio** (qué resuelve el sistema) de **funciones técnicas** (qué handlers/métodos las implementan) y sus relaciones.
3. **Dominio de datos (`data_models`):** entidades, generación (inputs, defaults, derivaciones), significado y consumo.
4. **Sistema técnico de datos (`data_system`):** motor (`SQLite`, `Postgres`, `Redis`, archivos, memoria), configuración (`WAL`, índices, timeouts), patrón (`CRUD`, *append-only*, CQRS, caché/TTL), transacciones, *locking* (pesimista/optimista), serialización, migraciones y rollback/respaldo.
5. **Contratos (`contracts`):** entradas, salidas, tipos, obligatoriedad, errores y garantías (idempotencia, atomicidad, orden).
6. **Reglas e invariantes (`rules`):** validaciones, precondiciones, límites y restricciones.
7. **Relaciones y flujos (`relations` + `flows`):** grafo de dependencias y secuencia de datos/control.
8. **Modelo de ejecución (`execution_model`):** comportamiento síncrono vs. asíncrono (`async/await`, hilos, colas, eventos, streaming), bloqueos y comunicación entre procesos.

---

## 3. Dinámica Operativa y Máquinas de Estados (`operational_dynamics`)
1. **Ciclo de vida del sistema (`system_lifecycle`):** arranque (inicialización, env/config, validación) y apagado (*graceful shutdown*, drenado, limpieza).
2. **Máquinas de estados (`state_machines`):** objeto de investigación de primera clase para capacidades, entidades, sesiones, transacciones y componentes:
   - Estados, transiciones válidas, quién puede dispararlas, precondiciones, efectos secundarios, reversibilidad y expiración/invalidación.
3. **Modos de fallo y recuperación (`failure_modes`):** comportamiento ante fallos parciales; distinguir estrictamente entre recuperación **implementada** vs. **teóricamente posible**.
4. **Fronteras de estado e I/O (`state_lifecycle` y `side_effects`):** estado volátil en RAM vs. persistente; contacto con red, filesystem, subprocesos, reloj y variables de entorno.
5. **Rutas críticas y límites (`performance_and_limits`):** cuellos de botella, cargas en memoria, contención de *locks*, límites de payload.
6. **Verificación e historia (`test_gaps` y `git_archaeology`):** qué prueban los tests reales vs. brechas de cobertura, y qué decisiones históricas explican el código actual.

---

## 4. Marco Teórico y Referentes (`theoretical_framework`)
Todo patrón identificado debe clasificarse obligatoriamente en una de cuatro categorías (sin atribuir patrones inexistentes):
- `Implementado` | `Parcialmente implementado` | `Compatible conceptualmente` | `Ausente o contrario al patrón`

Dimensiones:
1. **Patrones (`patterns`):** clasificación con evidencia exacta en código.
2. **Estándares y protocolos (`standards`):** RFCs, especificaciones y convenciones vigentes verificables.
3. **Decisiones y *trade-offs* (`tradeoffs`):** qué gana y qué sacrifica el diseño frente a alternativas.
4. **Seguridad y observabilidad (`security_and_ops`):** *trust boundaries*, mitigaciones (OWASP/CWE), manejo de secretos, logs y métricas.
5. **Alternativas de la industria (`industry_alternatives`) y referencias (`references`):** comparación frente a enfoques establecidos y fuentes oficiales verificables.

---

## 5. Especificaciones Lógicas y Huella del Lenguaje (`logic_specs`)
1. **Pruebas sobre la lógica (agnósticas al lenguaje):** escenarios *Given / When / Then*, invariantes y transiciones de `state_machines`. Se registran como **hipótesis** hasta contrastarlas con la ejecución real.
2. **Huella del lenguaje (`language_rationale`):** qué existe por restricciones o propiedades del lenguaje original (ej. *ownership*/`Result` en Rust vs. validaciones en runtime en lenguajes dinámicos) frente a la regla esencial del dominio.

---

## 6. Dimensiones Transversales de Rigor
1. **Procedencia y trazabilidad (`provenance`):** cada afirmación registra archivo, símbolo/línea, clasificación (`direct_evidence` vs. `architectural_inference`), nivel de confianza, commit/rama y herramientas usadas.
2. **Incertidumbre y discrepancias (`discrepancies`):** registro explícito de contradicciones (`claim_a` vs. `claim_b`, `evidence_a` vs. `evidence_b`, componente, estado de resolución) entre código, tests, documentación y configuración.
3. **Superficie y fronteras (`system_surface`):** dependencias internas/externas, APIs expuestas y consumidas, SO soportados, servicios requeridos, variables de entorno y secretos.
4. **Evaluación de reproducibilidad (`reproducibility`):** capacidad de compilar/ejecutar localmente, inicializar DB limpia, correr tests, usar fixtures/mocks y dependencias de reloj, red o aleatoriedad.

---

## 7. Arquitectura de Capas y Grupos de Capacidades MCP
Separación de responsabilidades:
- **Agente de inteligencia:** planifica, formula hipótesis, interpreta y decide qué investigar.
- **Servidor MCP:** expone contratos controlados, mantiene el estado de la investigación y evita repetir trabajo.
- **Motor determinista:** extracción vía AST, análisis estático, dependencias y Git.
- **Repositorio de conocimiento:** persistencia de evidencias, hallazgos, relaciones, discrepancias e investigaciones.

Grupos de capacidades MCP:
1. **Exploración:** adquisición determinista de evidencia (estructura, lenguajes, dependencias, configuración, Git, puntos de entrada).
2. **Reconstrucción:** registro/consulta de actores, capacidades, funciones, datos, contratos, invariantes, relaciones y flujos.
3. **Investigación:** análisis de máquinas de estados, fallos, patrones, estándares, seguridad y brechas de pruebas.
4. **Especificación:** escenarios *Given/When/Then*, invariantes formales, huella del lenguaje y reproducibilidad.
5. **Gestión de investigación (transversal):** estado de avance, dimensiones incompletas, preguntas abiertas y procedencia.
