### Trello (Updated Architecture)

This configuration uses the new **Secondary Authentication (App Tokens)** support. The Trello Token is now managed at the provider level, keeping the tool paths clean.

```json
[
  {
    "name": "Trello",
    "code": "trello",
    "baseUrl": "https://api.trello.com",
    "authenticationType": "API_KEY",
    "apiKeyLocation": "QUERY_PARAMETER",
    "apiKeyName": "key",
    "apiKeyValue": "<YOUR_TRELLO_API_KEY>",
    "secondaryApiKeyName": "token",
    "secondaryApiKeyValue": "<YOUR_TRELLO_TOKEN>",
    "secondaryApiKeyLocation": "QUERY_PARAMETER",
    "customHeaders": {
      "Content-Type": "application/json",
      "Accept": "application/json"
    },
    "tools": [
      {
        "name": "Trello - Listar mis tableros",
        "code": "trello-get-my-boards",
        "description": "Obtiene la lista de tableros a los que tiene acceso el usuario autenticado. Útil para obtener el board_id.",
        "endpointPath": "/1/members/me/boards",
        "httpMethod": "GET",
        "enabled": true,
        "isExportable": true,
        "parameters": []
      },
      {
        "name": "Trello - Listar listas de un tablero",
        "code": "trello-list-lists",
        "description": "Lista todas las columnas (listas) de un tablero de Trello. Útil para obtener los IDs de las columnas (list_id) antes de crear o mover tarjetas.",
        "endpointPath": "/1/boards/{board_id}/lists",
        "httpMethod": "GET",
        "enabled": true,
        "isExportable": true,
        "parameters": [
          {
            "name": "board_id",
            "type": "STRING",
            "description": "ID del tablero de Trello.",
            "required": true
          }
        ]
      },
      {
        "name": "Trello - Listar tarjetas de un tablero",
        "code": "trello-list-cards",
        "description": "Lista todas las tarjetas de un tablero de Trello. Devuelve nombre, descripción, lista y estado de cada tarjeta.",
        "endpointPath": "/1/boards/{board_id}/cards",
        "httpMethod": "GET",
        "enabled": true,
        "isExportable": true,
        "parameters": [
          {
            "name": "board_id",
            "type": "STRING",
            "description": "ID del tablero de Trello.",
            "required": true
          }
        ]
      }
    ]
  }
]
```
