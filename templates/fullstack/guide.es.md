## Prueba las notas en dos pantallas

Escribe un título, guarda una nota y márcala como completada. La lista se actualiza con `on_live [Note]` sin borrar el borrador. Puedes editar la interfaz en `src/views.ae`, los modelos en `src/models.ae` y el servicio en `src/services.ae`.

Deja `aether dev` en ejecución. En otra terminal, desde la misma carpeta, prepara el proyecto de Expo.

```sh
aether build
cd dist/mobile
npm install
npm run typecheck
npm start
```

Elige una versión de Expo Go compatible con SDK 52 en el simulador. En desarrollo, la API usa `http://localhost:3000` en iOS y `http://10.0.2.2:3000` en el emulador de Android. Si cambias el puerto o usas un teléfono físico, define `EXPO_PUBLIC_ORKALIO_API_URL` con la dirección de tu servidor accesible desde el dispositivo antes de iniciar Expo. Esta variable es pública.

Si el cliente móvil no tiene EventSource, consulta las notas cada cuatro segundos. Prueba a guardar una nota desde la web y espera a que aparezca en el móvil. Si pierdes la conexión, mantén la pantalla abierta para conservar el borrador en memoria. Al reconectar, pulsa **Actualizar lista** si sigue visible y revisa las notas antes de volver a guardar.
