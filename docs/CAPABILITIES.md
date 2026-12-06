# `new-personal-mcp` — Capacidades y Diseño por Casos de Uso

## 1. Propósito
`new-personal-mcp` es un servidor MCP escrito en Rust orientado a **investigar, diseccionar y organizar el conocimiento técnico de proyectos reales** (incluyendo software complejo o adquirido mediante ingeniería inversa), sin depender de *skills* estáticos extensos ni volcados genéricos de contexto.

Principios:
- **Evidencia verificable:** cada entidad, relación, regla o flujo debe quedar vinculado a `archivo:línea`.
- **Incremental y atómico:** cada capacidad nace de un caso de uso real y se valida con pruebas.
- **Lentes compactos bajo demanda:** las disciplinas técnicas (modelado de datos, diseño de interfaces, *clean code*, concurrencia/errores) se consultan como rúbricas cortas solo cuando se analizan.

---

## 2. Transporte y Protocolo (Núcleo MCP Dual)
El binario soportará dos modos de ejecución sobre un mismo motor de herramientas y sesiones:

1. **Modo `stdio`:**
   - JSON-RPC 2.0 delimitado por línea sobre `stdin`/`stdout`.
   - Ciclo estándar: `initialize` -> `notifications/initialized` -> `ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`.
   - Emisión de notificaciones hacia el cliente (`notifications/...`).
2. **Modo `Streamable HTTP` (`tokio` + `axum`):**
   - Endpoint `/mcp`:
     - `POST /mcp`: recepción de mensajes JSON-RPC 2.0 con respuesta JSON o stream SSE (`text/event-stream`).
     - `GET /mcp`: canal SSE para notificaciones del servidor (progreso de escaneo/indexado, eventos de sesión).
   - Aislamiento de sesión mediante `Mcp-Session-Id`.

---

## 3. Caso de Uso Principal: Radiografía de Dominio y Ejecución
Ante la pregunta *"¿Qué me puedes decir de este proyecto?"*, el MCP debe permitir extraer, organizar y consultar **7 dimensiones**:

1. **Funciones y capacidades (`functions`):**
   - Qué hace el sistema y cuáles son sus puntos de entrada (endpoints, comandos CLI, herramientas MCP, handlers, jobs).
2. **Dominio de datos (`data_models`):**
   - Qué datos existen y necesita cada función, cómo se generan (inputs, defaults, derivaciones), qué significan y dónde se consumen.
3. **Sistema técnico de datos (`data_system`):**
   - Cómo funciona la persistencia y el almacenamiento bajo el capó: motor (`SQLite`, `Postgres`, `Redis`, archivos, memoria), modo/configuración (`WAL`, índices, timeouts), patrón (`CRUD`, *append-only/event-sourced*, CQRS, caché/TTL), transacciones, concurrencia/*locking* (pesimista u optimista), serialización, migraciones y estrategia de rollback/respaldo.
4. **Contratos (`contracts`):**
   - Tipos de entrada y salida, campos obligatorios/opcionales, errores posibles y garantías (idempotencia, atomicidad, orden).
5. **Reglas e invariantes (`rules`):**
   - Validaciones, precondiciones, límites, permisos y restricciones de negocio.
6. **Relaciones y flujos (`relations` + `flows`):**
   - Grafo de dependencias entre entidades/funciones (`origen -> destino`, tipo de relación) y secuencia paso a paso del flujo de datos y control.
7. **Modelo de ejecución (`execution_model`):**
   - Comportamiento **síncrono vs. asíncrono** (`async/await`, `tokio`, hilos, colas, eventos, webhooks, SSE/streaming), bloqueos y comunicación entre procesos.

---

## 4. Dinámica Operativa y Ciclo de Vida (`operational_dynamics`)
Para entender cómo se comporta la solución en ejecución real, la investigación debe cubrir:

1. **Ciclo de vida del sistema (`system_lifecycle`):**
   - Arranque (orden de inicialización, carga de configuración/entorno, validación temprana) y apagado (*graceful shutdown*, drenado de tareas, limpieza).
2. **Ciclo de vida de cada capacidad (`capability_lifecycle`):**
   - **Activación:** qué dispara o instancia la capacidad/sesión/entidad.
   - **Máquina de estados y transiciones:** estados válidos, eventos que provocan cambios y acciones prohibidas por estado.
   - **Vigencia e invalidación:** cuándo expira o deja de ser válida (TTL, cambios externos, nuevo checkpoint).
   - **Cierre y limpieza:** cómo finaliza, libera recursos, archiva o revierte si se aborta.
3. **Modos de fallo y recuperación (`failure_modes`):**
   - Comportamiento ante fallos parciales (*rollback*, compensación, reintentos/*backoff*, *timeouts*, degradación controlada).
4. **Fronteras de estado (`state_lifecycle`):**
   - Qué vive solo en RAM (volátil) vs. qué persiste en disco/DB, y cómo se mantiene coherencia.
5. **Fronteras de I/O y determinismo (`side_effects`):**
   - Puntos de contacto con red, filesystem, subprocesos, reloj o variables de entorno.
6. **Rutas críticas y límites (`performance_and_limits`):**
   - Posibles cuellos de botella (cargas completas en memoria, *locks*, consultas N+1, límites de payload).
7. **Verificación e historia (`test_gaps` y `git_archaeology`):**
   - Qué invariantes prueban los tests reales vs. qué zonas carecen de cobertura, y qué decisiones históricas explican las guardas del código.

---

## 5. Marco Teórico, Estándares y Referentes (`theoretical_framework`)
Toda investigación exploratoria no solo describe qué hace el código observado, sino que lo contrasta contra el marco teórico y referentes de la industria:

1. **Patrones de arquitectura e ingeniería (`patterns`):**
   - Identificación de patrones aplicados (*Event Sourcing*, *CQRS*, *Hexagonal*, *Optimistic Locking*, *Outbox*, *Backpressure*, etc.) y dónde la implementación real sigue o adapta el patrón clásico.
2. **Estándares, especificaciones y protocolos (`standards`):**
   - RFCs, especificaciones y convenciones vigentes que gobiernan el sistema (ej. JSON-RPC 2.0, MCP Streamable HTTP, OAuth 2.0, OpenAPI, JSON Schema, POSIX).
3. **Decisiones y *trade-offs* (`tradeoffs`):**
   - Qué gana y qué sacrifica el diseño frente a alternativas conocidas de la industria (complejidad vs. rendimiento, consistencia vs. disponibilidad, portabilidad vs. dependencias).
4. **Seguridad, límites y observabilidad (`security_and_ops`):**
   - Fronteras de confianza (*trust boundaries*), prevención de vulnerabilidades (CWE/OWASP aplicables, manejo de secretos, aislamiento) y mecanismos de diagnóstico (logs, métricas, trazas).
5. **Referencias y estado del arte (`references`):**
   - Documentación oficial, papers, ADRs o proyectos referentes relacionados que expliquen el origen de la solución o posibles evoluciones.

---

## 6. Especificación de Pruebas sobre la Lógica y Huella del Lenguaje (`logic_specs`)
Una vez diagramados el dominio, la base teórica y los ciclos de vida, el siguiente nivel de entendimiento consiste en **abstraer la lógica en pruebas independientes de la implementación**:

1. **Pruebas sobre la lógica (agnósticas al lenguaje):**
   - Escenarios *Given / When / Then*, invariantes, transiciones válidas/inválidas de cada `capability_lifecycle`, casos límite y modos de fallo.
   - Permiten validar el comportamiento esencial del negocio o reimplementarlo en otro lenguaje (generado por IA o manualmente) sin depender del código original.
2. **Huella y razón del lenguaje (`language_rationale`):**
   - Aunque la lógica no dependa de un lenguaje específico, el lenguaje original explica **por qué** esa lógica tomó cierta forma (ej. *ownership*/`Result`/tipos suma en Rust, goroutines/canales en Go, validaciones en runtime en Python/JS).
   - Separa lo que es **regla esencial del dominio** de lo que es **restricción o idioma del lenguaje fuente**, evitando arrastrar artefactos accidentales al portar o rediseñar.

---

## 7. Lentes por Disciplina (Bajo Demanda)
En lugar de cargar instrucciones largas de forma permanente, el MCP expondrá lentes cortos y estructurados (vía recursos o herramientas dedicadas):
- **Dominio y Datos:** generación, ciclo de vida, cardinalidad, consistencia.
- **Interfaces y Contratos:** cohesión de parámetros, claridad de errores, compatibilidad.
- **Clean Code y Arquitectura:** acoplamiento, duplicación, límites de módulo, complejidad.
- **Ejecución y Resiliencia:** concurrencia, timeouts, cancelación, manejo de fallos.

---

## 8. Roadmap Atómico
- **Paso 0 (Completado):** Estructura base en Rust, repositorio Git en `main` y `.devcontainer/` mínimo (`rust:1-slim-bookworm`).
- **Paso 1:** Transporte dual (`--stdio` y `--http` con `tokio` + `axum`), handshake MCP, notificaciones y pruebas de integración.
- **Paso 2:** Herramientas deterministas de exploración inicial de código (manifiestos, puntos de entrada, estructuras de datos, señales `sync`/`async`).
- **Paso 3:** Modelo de registro/consulta de la radiografía (7 dimensiones), dinámica operativa/ciclos de vida, marco teórico, especificaciones de pruebas sobre la lógica (`logic_specs`) y lentes por disciplina.
