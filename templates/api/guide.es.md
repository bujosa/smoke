## Prueba la API

En otra terminal, crea un artículo y consulta la lista.

```sh
curl -X POST http://localhost:3000/api/items -H 'Content-Type: application/json' -d '{"name":"Café"}'
curl http://localhost:3000/api/items
```

Usa el identificador devuelto para consultar, renombrar o eliminar un artículo con GET, PATCH o DELETE en `/api/items/:id`. PATCH recibe un campo JSON `name`.

Las rutas son públicas para desarrollo local. Añade permisos antes de exponer el servicio. Con `aether openapi --out openapi.json` puedes exportar el contrato.
