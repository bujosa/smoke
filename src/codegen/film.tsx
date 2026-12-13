import { WebView as __ae_FilmSurface } from "react-native-webview";
import { AppState as __ae_FilmState } from "react-native";

type __ae_Film = {
  width?: number;
  height?: number;
  background?: string;
  alt?: string;
  fps?: number;
  duration?: number;
  paused?: boolean;
  time?: number;
  draw: (frame_ms: number, seconds: number, progress: number) => unknown[];
};
// Only trusted renderer code gets embedded. The user's draw function runs
// in the app, passing data to the WebView, never JS source or markup.
const __ae_filmSource = { html: __AE_FILM_DOC__ };
function __ae_Canvas({ spec }: { spec: __ae_Film }) {
  const ref = React.useRef<__ae_FilmSurface>(null);
  const reduced = React.useSyncExternalStore(__ae_watchMotion, () => __ae_reduced);
  const [active, setActive] = React.useState(__ae_FilmState.currentState === "active");
  React.useEffect(() => {
    const sub = __ae_FilmState.addEventListener("change", (s) => setActive(s === "active"));
    return () => sub.remove();
  }, []);
  const dimension = (v: number | undefined, d: number) => Math.max(1, Math.min(4096, Math.round(v ?? d)));
  const ratio = dimension(spec.width, 960) / dimension(spec.height, 540);
  const config = JSON.stringify({
    options: { ...spec, paused: !!spec.paused || reduced !== false || !active },
  });
  // Send even when only a captured parameter (e.g. circle color) changes.
  const refresh = () => ref.current?.postMessage(config);
  React.useEffect(refresh, [spec, config]);
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={spec.alt || "Canvas"}
      pointerEvents="none"
      style={{ width: "100%", aspectRatio: ratio, overflow: "hidden", backgroundColor: spec.background || "#07132A" }}
    >
      <__ae_FilmSurface
        ref={ref}
        source={__ae_filmSource}
        style={{ backgroundColor: "transparent" }}
        originWhitelist={["*"]}
        allowFileAccess={false}
        domStorageEnabled={false}
        onShouldStartLoadWithRequest={(req) =>
          req.url === "about:blank" || req.url.startsWith("data:text/html")
        }
        scrollEnabled={false}
        setSupportMultipleWindows={false}
        onLoadEnd={refresh}
        onMessage={(e) => {
          const { id, time } = JSON.parse(e.nativeEvent.data);
          if (!Array.isArray(time) || time.length !== 3 || !time.every(Number.isFinite)) return;
          const layers = spec.draw(time[0], time[1], time[2]);
          ref.current?.postMessage(JSON.stringify({ id, seconds: time[1], layers }));
        }}
      />
    </View>
  );
}
