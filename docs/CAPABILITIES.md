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

## 4. Marco Teórico, Estándares y Referentes (`theoretical_framework`)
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

## 5. Lentes por Disciplina (Bajo Demanda)
En lugar de cargar instrucciones largas de forma permanente, el MCP expondrá lentes cortos y estructurados (vía recursos o herramientas dedicadas):
- **Dominio y Datos:** generación, ciclo de vida, cardinalidad, consistencia.
- **Interfaces y Contratos:** cohesión de parámetros, claridad de errores, compatibilidad.
- **Clean Code y Arquitectura:** acoplamiento, duplicación, límites de módulo, complejidad.
- **Ejecución y Resiliencia:** concurrencia, timeouts, cancelación, manejo de fallos.

---

## 6. Roadmap Atómico
- **Paso 0 (Completado):** Estructura base en Rust, repositorio Git en `main` y `.devcontainer/` mínimo (`rust:1-slim-bookworm`).
- **Paso 1:** Transporte dual (`--stdio` y `--http` con `tokio` + `axum`), handshake MCP, notificaciones y pruebas de integración.
- **Paso 2:** Herramientas deterministas de exploración inicial de código (manifiestos, puntos de entrada, estructuras de datos, señales `sync`/`async`).
- **Paso 3:** Modelo de registro/consulta de la radiografía (7 dimensiones), marco teórico/referentes y lentes por disciplina.
