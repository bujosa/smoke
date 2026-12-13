## Run the Expo project

Edit `theme Calma` in `app.ae` to change the color, spacing and heading animation on web and native.

The dev server previews the interface in a browser. To start the native project after building, use npm from Node.js.

```sh
cd dist/mobile
npm install
npm run typecheck
npm start
```

Open the project in Expo Go for SDK 52 on a compatible device or simulator. The session counter works without a backend. Haptic feedback depends on device support. Edit the Aether source and rebuild from the project root to update the generated app.
