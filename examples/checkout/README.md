# Una entrada con Stripe Checkout en modo de prueba

La entrada cuesta 25 USD. El servidor fija el precio. El archivo [app.oki](app.oki) declara los modelos, los permisos, los endpoints y las pruebas. El adaptador [stripe.mjs](stripe.mjs) usa `extern` para llamar al proveedor desde Node.

## Compruébalo sin cuenta ni conexión al proveedor

Desde la raíz del proyecto o del kit, con `orkalio` en tu PATH, ejecuta

```sh
orkalio test examples/checkout/app.oki
node --test tests/checkout.mjs
```

La primera prueba usa una compra ficticia. La segunda compila el servidor y simula las respuestas de Stripe en memoria. Comprueba que dos visitantes no comparten pedidos y que una referencia, importe, moneda, sesión o modalidad incorrectos impiden la confirmación. Repite tanto el inicio como la confirmación del pedido.

## Qué hace cada petición

Si quieres conectar tu propia cuenta de prueba, configura `STRIPE_SECRET_KEY` con una clave de prueba en el entorno del servidor y `ORKALIO_CHECKOUT_ORIGIN` con el origen HTTPS de tu web, sin ruta ni barra final. La web debe tener páginas `/gracias` y `/cancelado`. El ejemplo solo incluye la API. Mantén la clave fuera del código, el historial de la terminal, los registros y el cliente. Arranca desde la raíz con `ORKALIO_HOST=127.0.0.1 orkalio dev examples/checkout/app.oki`.

1. `POST /api/visitas` devuelve una cadena JSON. Conserva su valor en memoria durante la visita. Caduca en una hora. Envía `Authorization: Bearer <valor>` en las llamadas siguientes.
2. `POST /api/pagos/uno` crea una [sesión de Checkout](https://docs.stripe.com/api/checkout/sessions/create). Abre el campo `enlace` en el navegador. El servidor vincula el pedido al visitante y envía una [clave de idempotencia](https://docs.stripe.com/api/idempotent_requests). Reutilizar `uno` con la misma visita devuelve la sesión guardada.
3. `POST /api/pagos/uno/confirmar` [consulta la sesión](https://docs.stripe.com/api/checkout/sessions/retrieve) y responde `true` al comprobar el pago. `false` significa que falta confirmación. Volver a la página de éxito por sí solo nunca marca el pedido como pagado.

Este ejemplo rechaza las claves de producción. Es una demostración con visitantes anónimos. Una sesión de pago caducada necesita otro identificador de pedido. Para entregar productos hacen falta identidad persistente, recuperación de pedidos, notificaciones verificadas, conciliación, pruebas contra el proveedor y revisión de seguridad.
