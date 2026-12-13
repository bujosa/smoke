## Your first endpoint

While the server runs, open a second terminal and run

```sh
curl -i http://localhost:3000/hello
```

Expect `200 OK` and the JSON string `"Hello, world!"`. JSON strings include quotation marks.

1. `service Greetings` groups server functions.
2. `@get "/hello"` connects a GET request to `hello()`.
3. `-> String` declares a text result. The function returns its last expression.
4. `test` calls the function directly. The curl request also checks the route.

Change the message in `app.ae`, save and reload. Update the matching assertion and run `aether test`. You can inspect [the generated API documentation](http://localhost:3000/_orkalio/docs). This example is public.
