# `new-personal-mcp` — Modelo Conceptual y Contrato de Capacidades

`new-personal-mcp` es una plataforma general de ingeniería inversa asistida por IA cuyo propósito es **investigar, documentar, comparar y reconstruir** sistemas de software a partir de su implementación real. A diferencia de herramientas que se limitan a resumir archivos, la plataforma busca reconstruir el conocimiento técnico de un sistema con trazabilidad verificable hasta poder abstraer su lógica de forma independiente del lenguaje.

Toda la arquitectura de la plataforma se sostiene sobre un principio rector:

> **El motor debe ser responsable de descubrir y localizar evidencia; el agente debe ser responsable de interpretarla; y el sistema debe ser responsable de conservar la distinción entre ambas cosas.**

---

## 1. Niveles de Rigor Epistémico

Para evitar que una investigación mezcle hechos comprobados con suposiciones o juicios de estilo, el conocimiento reconstruido se organiza en tres niveles progresivos. El **Nivel 1 (Observación)** reúne evidencia directa extraída del repositorio, incluyendo código fuente, árboles sintácticos, configuración, dependencias, pruebas e historial Git. El **Nivel 2 (Comprensión)** organiza esa evidencia en una representación coherente del sistema: actores, capacidades, funciones, modelos de datos, contratos, invariantes, relaciones, flujos y máquinas de estados. Finalmente, el **Nivel 3 (Abstracción)** eleva lo comprendido hacia conocimiento independiente de la implementación, contrastando patrones de la industria, evaluando decisiones técnicas y formulando especificaciones lógicas separadas de los detalles accidentales del lenguaje.

Mantener esta separación obliga a distinguir en todo momento tres planos que suelen confundirse al analizar software: lo que el código efectivamente hace, lo que su autor aparentemente pretendía hacer y lo que debería hacer según las buenas prácticas de ingeniería.

---

## 2. Radiografía de Dominio y Ejecución

La comprensión estructural de cualquier repositorio se articula alrededor de un modelo común de ocho dimensiones. Sin embargo, no todos los proyectos responden a la estructura de una aplicación de negocio; una biblioteca criptográfica, un CLI o un motor de almacenamiento tienen fronteras distintas. Por ello, este esquema actúa como marco de referencia y no como una plantilla rígida: cuando una dimensión no exista o no haya sido examinada, el sistema debe registrarla explícitamente como `not_applicable`, `not_found`, `unknown` o `not_investigated`, sin rellenar huecos mediante invenciones.

En el plano de interacción y comportamiento, la investigación identifica primero a los **actores clave (`actors`)** —usuarios finales, agentes, servicios externos, procesos programados u operadores— junto con sus permisos y fronteras de confianza. A partir de ellos se reconstruyen las **capacidades y funciones (`capabilities` y `functions`)**, cuidando una distinción fundamental: una función técnica no equivale necesariamente a una capacidad de dominio. Varias funciones técnicas como crear, validar, cargar y evaluar una regla conforman juntas una única capacidad de dominio, por lo que el sistema debe representar ambos niveles y sus vínculos en lugar de producir un mero inventario de métodos. Al mismo tiempo, la plataforma evalúa la **profundidad estructural** de los módulos (*deep vs. shallow modules*), localizando sus puntos de acoplamiento (*seams*), distinguiendo si una interfaz concentra complejidad útil (*leverage* y *locality*) o si actúa como mero intermediario superficial detectable mediante el *deletion test*.

En el plano de la información, se separa deliberadamente el **dominio de datos (`data_models`)** del **sistema técnico de datos (`data_system`)**. El dominio de datos describe qué entidades existen, qué información requiere cada función, cómo se generan los valores (entradas externas, valores por defecto o derivaciones), qué términos canónicos forman el **glosario de dominio** (libre de detalles de implementación para detectar conceptos ambiguos o sobrecargados) y dónde se consumen. El sistema técnico de datos explica cómo opera la persistencia bajo el capó: qué motor utiliza (`SQLite`, `Postgres`, `Redis`, archivos o memoria), su configuración operativa (`WAL`, índices, *timeouts*), el patrón de almacenamiento (`CRUD`, *append-only/event-sourced*, CQRS, caché con TTL), la gestión de transacciones, los mecanismos de concurrencia y *locking* (pesimista u optimista), la serialización, las migraciones y las estrategias de *rollback* o respaldo.

Las fronteras y el comportamiento dinámico de ese dominio se completan con los **contratos (`contracts`)**, que detallan entradas, salidas, tipos, obligatoriedad, errores posibles y garantías de ejecución (como idempotencia, atomicidad u orden); las **reglas e invariantes (`rules`)**, que capturan validaciones, precondiciones y restricciones; las **relaciones y flujos (`relations` + `flows`)**, que trazan el grafo de dependencias y la secuencia de datos y control; y el **modelo de ejecución (`execution_model`)**, encargado de revelar si el sistema opera de forma síncrona, asíncrona (`async/await`, hilos, colas, eventos, *streaming*) o híbrida, dónde ocurren bloqueos y cómo se comunican sus procesos.

---

## 3. Dinámica Operativa y Máquinas de Estados

Conocer la estructura estática de un sistema no basta para entender cómo se comporta en ejecución real. La dimensión de **dinámica operativa (`operational_dynamics`)** comienza examinando el **ciclo de vida del sistema (`system_lifecycle`)**, desde su orden de inicialización, carga de configuración y validaciones de arranque hasta su apagado (*graceful shutdown*, drenado de tareas y limpieza de recursos).

Más allá del proceso global, la plataforma eleva las **máquinas de estados (`state_machines`)** a objetos de investigación de primera clase, aplicables tanto a capacidades completas como a entidades, sesiones, transacciones o componentes internos. Para cada máquina de estados se busca establecer no solo qué estados existen, sino quién puede provocar cada transición, qué precondiciones deben cumplirse, qué efectos secundarios ocurren, qué información cambia, cuándo expira o se invalida su vigencia, si la transición es reversible y cómo termina o se limpia el recurso.

Este análisis se complementa evaluando los **modos de fallo y recuperación (`failure_modes`)**, donde resulta indispensable distinguir entre la recuperación efectivamente implementada en el código y la recuperación que solo sería teóricamente posible, evitando atribuir al software mecanismos de *rollback* o compensación inexistentes. A su vez, se delimitan las **fronteras de estado e I/O (`state_lifecycle` y `side_effects`)** para separar lo que vive de forma volátil en memoria de lo que persiste en disco o base de datos, y para localizar todos los puntos de contacto con red, sistema de archivos, subprocesos, reloj o variables de entorno. Finalmente, se documentan las **rutas críticas y límites (`performance_and_limits`)** —como cargas completas en memoria, contención de *locks* o límites de tamaño— junto con la **verificación e historia (`test_gaps` y `git_archaeology`)**, que contrastan qué invariantes están realmente cubiertos por pruebas frente a qué decisiones históricas explican las guardas defensivas del código.

---

## 4. Marco Teórico y Referentes

Toda investigación rigurosa contrasta lo observado en el código contra el marco teórico y las prácticas establecidas de la industria. Sin embargo, atribuir patrones arquitectónicos de forma ligera introduce falsos positivos graves: usar SQLite no implica implementar CQRS, tener una tabla de eventos no equivale a *Event Sourcing*, ni emplear `tokio` significa contar con una arquitectura de actores. Por ello, todo patrón identificado en `patterns` debe clasificarse obligatoriamente en una de cuatro categorías respaldadas por evidencia: `Implementado`, `Parcialmente implementado`, `Compatible conceptualmente` o `Ausente o contrario al patrón`.

Junto a esa clasificación, el marco teórico recoge los **estándares y protocolos (`standards`)** vigentes aplicables (RFCs, JSON-RPC, MCP, OAuth, JSON Schema, POSIX), las **decisiones y *trade-offs* (`tradeoffs`)** que explican qué gana y qué sacrifica el diseño frente a otras opciones —registrando explícitamente como decisiones arquitectónicas duraderas solo aquellas difíciles de revertir, sorprendentes sin contexto y fruto de una elección real entre alternativas—, el análisis de **seguridad y observabilidad (`security_and_ops`)** sobre fronteras de confianza, mitigaciones, secretos, logs y métricas, y la comparación frente a **alternativas conocidas de la industria (`industry_alternatives`)** apoyada siempre en **referencias primarias verificables (`references`)** como código fuente, especificaciones oficiales o documentación de primera mano.

---

## 5. Especificaciones Lógicas y Huella del Lenguaje

Una vez comprendidos el dominio, los contratos y las máquinas de estados, la plataforma permite abstraer la lógica esencial del sistema en **especificaciones lógicas (`logic_specs`)** independientes del lenguaje de programación. Estas especificaciones toman la forma de escenarios *Given / When / Then*, invariantes y transiciones válidas o inválidas, permitiendo validar el comportamiento esencial o reimplementarlo en otro lenguaje. No obstante, toda prueba o especificación generada por el agente durante el análisis debe registrarse explícitamente como **hipótesis** mientras no sea contrastada contra la ejecución real del sistema.

Dado que el lenguaje original influye en cómo se materializa una idea, la especificación se acompaña de la **huella del lenguaje (`language_rationale`)**. Este apartado explica qué decisiones provienen de garantías o restricciones del lenguaje fuente —por ejemplo, el uso de `Result` y *ownership* en Rust para impedir estados inválidos en compilación frente a validaciones defensivas en tiempo de ejecución en lenguajes dinámicos— separando así la regla esencial del dominio de los artefactos propios de su implementación original.

---

## 6. Controles Transversales de Rigor

Para sostener la confiabilidad de la plataforma, cuatro controles atraviesan todas las dimensiones anteriores. La **procedencia y trazabilidad (`provenance`)** exige que cada afirmación conserve su origen exacto: archivo, símbolo o línea, clasificación entre evidencia directa (`direct_evidence`) e inferencia arquitectónica (`architectural_inference`), nivel de confianza, rama/commit investigado y herramientas empleadas.

El registro de **incertidumbre y discrepancias (`discrepancies`)** documenta contradicciones reales encontradas en el código —como documentación desactualizada frente a tests, código muerto o configuraciones divergentes— mediante pares de afirmaciones y evidencias enfrentadas (`claim_a`/`evidence_a` frente a `claim_b`/`evidence_b`) y su estado de resolución, evitando que el agente oculte incoherencias. La **superficie y fronteras del sistema (`system_surface`)** delimita dependencias internas y externas, APIs expuestas y consumidas, sistemas operativos, servicios requeridos, variables de entorno y secretos. Por último, la **evaluación de reproducibilidad (`reproducibility`)** verifica si el sistema puede compilarse y ejecutarse localmente, inicializar una base de datos limpia, correr su suite de pruebas, disponer de *fixtures*, construir un **bucle de retroalimentación mínimo y determinista** para aislar y contrastar hipótesis falsables sobre fallos o comportamientos, o depender de factores externos como reloj, red o aleatoriedad.

---

## 7. Contrato Conceptual de Extracción y Lógica de Investigación

La plataforma separa el razonamiento semántico del agente de la extracción determinista del motor de análisis. Antes de elegir tecnologías concretas de parseo o análisis estático, el contrato entre ambos se rige por seis garantías conceptuales:

1. **Precisión, cobertura y zonas ciegas:** ningún analizador determinista posee cobertura o precisión absoluta frente a macros, metaprogramación, reflexión, despacho dinámico o código generado. Todo resultado de extracción debe declarar la identidad y capacidades del analizador, los archivos escaneados u omitidos, sus limitaciones conocidas y los elementos que no pudo resolver (`unresolved`).
2. **Naturaleza epistémica de las relaciones:** un grafo estático no demuestra el flujo real de ejecución. Toda relación registrada entre componentes debe indicar explícitamente su naturaleza: `static_reference` (enlace sintáctico o de importación/llamada observado en código), `runtime_observed` (relación confirmada mediante ejecución real de pruebas, trazas o logs) o `semantic_inference` (conexión deducida por el agente ante mecanismos indirectos como colas, eventos o inyección dinámica).
3. **Expansión contextual por vecindad:** la lectura dirigida del agente no puede quedar encerrada en el rango de líneas de una función aislada. El contrato de exploración debe permitir expandir la ventana de contexto hacia los tipos e interfaces que recibe o devuelve un símbolo, sus invocadores e invocados directos, la configuración o variables de entorno asociadas y las pruebas que ejercitan ese flujo.
4. **Estados de completitud del conocimiento:** inspeccionar archivos no equivale a comprender una dimensión. Cada unidad o dimensión investigada progresa a través de cuatro estados explícitos: `evidence_collected` (datos extraídos sin interpretar), `analyzed` (lectura y reconstrucción preliminar realizadas), `hypothesis_pending` (existen supuestos, `logic_specs` o discrepancias sin contrastar) y `verified` (contrastado con evidencia directa suficiente y ejecución cuando aplique, conservando explícitas sus limitaciones residuales).
5. **Investigación orientada por objetivos:** la plataforma debe soportar tanto investigaciones panorámicas (`panoramic`), orientadas a trazar el mapa general de un repositorio, como investigaciones dirigidas (`targeted`), enfocadas en una capacidad, módulo, flujo o pregunta puntual sin exigir la reconstrucción completa del sistema.
6. **Extensibilidad mediante adaptadores:** en lugar de aspirar a un analizador semántico universal inviable, la arquitectura define un contrato común de salida normalizada para que puedan incorporarse analizadores especializados por lenguaje, manifiestos, Git o ejecución, declarando cada uno sus capacidades, garantías y límites.
