# Guía de Estandarización y Creación de Herramientas para Invok

Esta guía describe el flujo de trabajo estándar para analizar, diseñar, documentar e integrar nuevas herramientas (API Tools) dentro del catálogo de recetas JSON de Invok. 

> [!IMPORTANT]
> El proceso específico de recolección de metadatos (rutas, parámetros, tipos de datos) **puede variar significativamente según el proveedor de la API**. Algunos proveedores exponen especificaciones estándar como OpenAPI/Swagger, mientras que otros requieren scraping interactivo del DOM o lectura manual de la documentación.

---

## 1. Métodos de Recolección de Datos por Proveedor

Dependiendo del nivel de soporte de la API del proveedor, debes elegir uno de los siguientes enfoques de recolección:

### Enfoque A: Especificaciones Estándar (OpenAPI/Swagger/Postman)
Si el proveedor ofrece especificaciones listas para importar (ej. Stripe, GitHub, Twilio):
1. **Descargar la especificación**: Obtén el archivo `.json` o `.yaml`.
2. **Utilizar el Importador de Invok**: Sube la especificación directamente en la interfaz de Invok o mediante el endpoint `/api/import` para pre-generar los esquemas y mapeos de autenticación de forma automática.
3. **Limpieza de Descripciones**: Asegúrate de que las descripciones largas no saturen la base de datos (Invok sanitiza automáticamente las etiquetas HTML mediante `DescriptionSanitizer`).

### Enfoque B: APIs sin Especificaciones Estándar (Scraping Interactivo)
Si el proveedor documenta sus rutas de forma dinámica en un portal web interactivo sin exponer esquemas legibles por máquina (ej. Odoo Runtime Doc):
1. **Automatización con Playwright**:
   - Escribe un script en Python/Node.js usando Playwright para navegar el portal.
   - Si la página filtra campos o es una Single Page Application (SPA), realiza clicks programáticos (ej. expandir acordeones, marcar "Select all") para forzar al DOM a renderizar los metadatos completos.
   - Extrae los parámetros desde las tablas del DOM (`name`, `type`, `description`, `required`).
2. **Exportación Intermedia**: Guarda los campos extraídos en un JSON temporal (`provider_fields.json`) para estructurar los payloads.

### Enfoque C: Documentación Estática (Análisis Manual)
Si solo hay archivos PDF o tablas de documentación estática:
1. Diseña un JSON base que represente los endpoints, métodos HTTP, cabeceras requeridas y la estructura exacta del JSON del body.

---

## 2. Estructura Estándar de una Receta de Invok

Cada receta JSON en la carpeta `docs/casos-de-uso/` debe seguir el siguiente esquema para asegurar su portabilidad y fácil consumo por los agentes de IA:

```json
[
  {
    "name": "Nombre de la API (ej. Stripe 2026-05)",
    "code": "stripe",
    "baseUrl": "https://api.stripe.com",
    "authenticationType": "BEARER_TOKEN",
    "apiKeyLocation": "HEADER",
    "apiKeyName": "Authorization",
    "apiKeyValue": "<YOUR_API_KEY>",
    "customHeaders": {
      "Content-Type": "application/json"
    },
    "tools": [
      {
        "name": "Nombre amigable de la herramienta (ej. CRM - Crear lead)",
        "code": "slug-identificador-unico",
        "description": "Explicación clara y concisa de qué hace la herramienta y qué devuelve. Evitar placeholders o HTML.",
        "endpointPath": "/v1/leads",
        "httpMethod": "POST",
        "enabled": true,
        "isExportable": true,
        "bodyPayloadTemplate": "{\"name\": \"{{name}}\", \"email\": \"{{email}}\"}",
        "parameters": [
          {
            "name": "name",
            "type": "STRING",
            "description": "Nombre de la persona o contacto.",
            "required": true,
            "defaultValue": ""
          },
          {
            "name": "email",
            "type": "STRING",
            "description": "Correo electrónico de contacto.",
            "required": false,
            "defaultValue": ""
          }
        ]
      }
    ]
  }
]
```

---

## 3. Reglas de Estandarización de Parámetros

Para que un LLM (Modelo de Lenguaje) entienda de manera óptima cómo invocar las herramientas creadas, aplica siempre estas reglas:

1. **Tipos de Datos Consistentes**: Mapea los tipos nativos del proveedor a los tipos soportados por el motor de Invok:
   * `char`, `varchar`, `text`, `string`, `html` $\rightarrow$ `STRING`
   * `integer`, `float`, `double`, `monetary` $\rightarrow$ `NUMBER`
   * `boolean` $\rightarrow$ `BOOLEAN`
2. **Descripciones Limpias (Sin HTML)**: Las descripciones de los parámetros deben estar en lenguaje natural, claras y sin etiquetas de formato como `<p>` o `<a>` para evitar gasto innecesario de tokens en la ventana de contexto del LLM.
3. **Valores por Defecto**:
   * Si un parámetro es opcional y de tipo `STRING`, usa `""` como valor predeterminado.
   * Si es de tipo `NUMBER` y es un límite o paginación, define un valor sensato (ej. `"10"`).
4. **Body Payload Templates**: Los placeholders dinámicos del cuerpo de la petición deben usar doble llave `{{mi_parametro}}` para permitir la inyección de variables en tiempo de ejecución.

---

## 4. Flujo de Trabajo para Nuevas Integraciones

```mermaid
graph TD
    A[Nueva API / Requerimiento] --> B{¿Tiene OpenAPI/Swagger?}
    B -- Sí --> C[Descargar JSON/YAML e importar en Invok]
    B -- No --> D{¿Tiene Portal Interactivo?}
    D -- Sí --> E[Crear script de Playwright para extraer tablas]
    D -- No --> F[Analizar documentación manual y mapear a JSON]
    C --> G[Sanitizar descripciones y validar JSON]
    E --> H[Generar recetas JSON usando script de mapeo]
    F --> G
    H --> G
    G --> I[Guardar receta en docs/casos-de-uso/NombreAPI.md]
    I --> J[Probar herramienta en entorno local/Invok UI]
```
