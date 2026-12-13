## Explore the notes app

Add a note and mark it complete. Edit the screens in `src/views.ae`, the data in `src/models.ae` and the API in `src/services.ae`. A default build generates `dist/web`, `dist/server` and `dist/mobile`.

## Use the mobile client

Keep `aether dev` running in the project root. In a second terminal, from the same folder, run

```sh
aether build
cd dist/mobile
npm install
npm run typecheck
npm start
```

Use Expo Go for SDK 52. In development, the iOS simulator uses `http://localhost:3000` and the Android emulator uses `http://10.0.2.2:3000`. For a phone or another port, set `EXPO_PUBLIC_ORKALIO_API_URL` to a reachable server URL before starting Expo. Use public values only.

Save a note in the browser while typing a draft in the app. The list updates through `on_live [Note]`. Mobile clients without EventSource check every four seconds. If the server stops, keep this screen open to retain the draft. When the server returns, check the list before saving again.

 Keep `aether-runtime.js` alongside `App.tsx` when copying the Expo project.
