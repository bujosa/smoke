## Process an article

With the development server running, open a second terminal and submit a title.

```sh
curl -X POST http://localhost:3000/api/articles -H 'Content-Type: application/json' -d '{"title":"Hello World"}'
curl http://localhost:3000/_orkalio/queues
```

Replace `:id` in `GET /api/articles/:id` with the returned ID. The worker sets the slug to `hello-world`. Check `storage` in the queue statistics. The `sqlite` store keeps pending and dead jobs across restarts using the same local file. The `memory` store loses them on restart.

One transaction inserts the article and queues its ID on `article.slug`. Each POST creates a new article. Delivery can repeat, so the worker first checks for an existing slug. These sample routes are public.

`@retries 2` allows two attempts in total. Exhausted jobs move to `dead`. To replay one from an authorized server operation, retain the job ID returned by `queue.enqueue` and use `queue.retry(id)`. The job ID differs from the article ID.
