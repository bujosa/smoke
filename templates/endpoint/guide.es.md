## Tu primer endpoint

Con el servidor en marcha, ejecuta en otra terminal

```sh
curl -i http://localhost:3000/hello
```

Verás `200 OK` y la cadena JSON `"Hello, world!"`. Las comillas son parte del formato JSON.

1. `service Saludos` agrupa las funciones del servidor.
2. `@get "/hello"` conecta la ruta a `saludar()`. Un navegador usa GET al abrir el enlace.
3. `-> String` indica que la función devuelve texto. La última expresión es el resultado.
4. `test` llama a la función directamente. `curl` también comprueba el método y la ruta.

Prueba cambiar el mensaje en `app.ae`, guarda y recarga el navegador. Cambia también el texto esperado en `assert` y ejecuta `aether test`. Consulta [el contrato generado](http://localhost:3000/_orkalio/docs). Esta ruta de ejemplo es pública.
