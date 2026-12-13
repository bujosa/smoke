## Try a request

Use `GET /api/hello/Ada` with the local dev server. A build produces a Fetch API worker in `dist/edge/worker.mjs`. To exercise the compiled worker locally, run this command in the project root.

```sh
node --input-type=module -e 'import worker from "./dist/edge/worker.mjs"; const res = await worker.fetch(new Request("https://example.test/api/hello/Ada")); console.log(await res.json())'
```

The example stores no data and requires no cloud account.
