## Procesa un artículo

Con el servidor de desarrollo en ejecución, abre otra terminal y crea un artículo.

```sh
curl -X POST http://localhost:3000/api/articles -H 'Content-Type: application/json' -d '{"title":"Hello World"}'
curl http://localhost:3000/_orkalio/queues
```

Sustituye `:id` en `GET /api/articles/:id` por el identificador devuelto. En unos instantes el campo `slug` tendrá el valor `hello-world`. En las estadísticas, `storage` indica `sqlite` cuando la cola usa un archivo y `memory` cuando los trabajos se pierden al reiniciar.

El registro y el trabajo `article.slug` se crean en una transacción. El worker recibe el ID del artículo. Puede recibirlo más de una vez, así que comprueba si ya tiene un slug. Cada POST crea un artículo nuevo. Las rutas de ejemplo son públicas.

`@retries 2` permite dos intentos en total. Un trabajo agotado pasa a `dead`. Para reintentarlo en una operación autorizada del servidor guarda el ID devuelto por `queue.enqueue` y usa `queue.retry(id)`. El ID del trabajo y el del artículo son distintos.
