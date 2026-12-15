### Trello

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
    "customHeaders": {
      "Content-Type": "application/json",
      "Accept": "application/json"
    },
    "tools": [
      {
        "name": "Trello - Listar mis tableros",
        "code": "trello-get-my-boards",
        "description": "Obtiene la lista de tableros a los que tiene acceso el usuario autenticado. Útil para obtener el board_id.",
        "endpointPath": "/1/members/me/boards?token=<YOUR_TRELLO_TOKEN>",
        "httpMethod": "GET",
        "enabled": true,
        "isExportable": true,
        "parameters": []
      },
      {
        "name": "Trello - Listar listas de un tablero",
        "code": "trello-list-lists",
        "description": "Lista todas las columnas (listas) de un tablero de Trello. Útil para obtener los IDs de las columnas (list_id) antes de crear o mover tarjetas.",
        "endpointPath": "/1/boards/{board_id}/lists?token=<YOUR_TRELLO_TOKEN>",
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
        "endpointPath": "/1/boards/{board_id}/cards?token=<YOUR_TRELLO_TOKEN>",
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