## Try the API

With the dev server running, use a second terminal.

```sh
curl -X POST http://localhost:3000/api/items -H 'Content-Type: application/json' -d '{"name":"Notebook"}'
curl http://localhost:3000/api/items
```

Use the returned `id` in place of `:id`.

| Method | Path | Action |
|---|---|---|
| GET | /api/items | List items |
| POST | /api/items | Create an item with a JSON `name` |
| GET | /api/items/:id | Read an item |
| PATCH | /api/items/:id | Rename it with a JSON `name` |
| DELETE | /api/items/:id | Remove it |

The example has public routes for local development. Add access controls before sharing a writable service. Generate the contract with `aether openapi --out openapi.json`. After building, use `node dist/server/server.mjs` or `bun dist/server/server.mjs` to start the compiled API.
