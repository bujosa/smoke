import { WebView as __ae_LandWindow } from "react-native-webview";
import { AppState as __ae_LandAppState } from "react-native";

type __ae_LandscapeProps = {
  sky?: string;
  terrain?: string;
  seed?: number;
  wind?: number;
  intensity?: number;
  speed?: number;
  time?: number;
  village?: boolean;
  paused?: boolean;
  alt?: string;
};

// Only the compiler's renderer goes in the document. Application data is
// posted as JSON after load instead of interpolating source into a script.
const __ae_landSource = { html: __AE_LAND_DOCUMENT__ };
function __ae_Landscape({ alt, ...props }: __ae_LandscapeProps) {
  const panel = React.useRef<__ae_LandWindow>(null);
  const reduced = React.useSyncExternalStore(__ae_watchMotion, () => __ae_reduced);
  const [active, setActive] = React.useState(__ae_LandAppState.currentState === "active");
  React.useEffect(() => {
    const subscription = __ae_LandAppState.addEventListener("change", (state) =>
      setActive(state === "active"),
    );
    return () => subscription.remove();
  }, []);
  const message = JSON.stringify({ ...props, paused: !!props.paused || reduced !== false || !active });
  const send = React.useCallback(() => panel.current?.postMessage(message), [message]);
  React.useEffect(send, [send]);
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={alt || "Landscape"}
      pointerEvents="none"
      style={{ width: "100%", aspectRatio: 16 / 9, backgroundColor: "#081731", overflow: "hidden" }}
    >
      <__ae_LandWindow
        ref={panel}
        source={__ae_landSource}
        originWhitelist={["*"]}
        onShouldStartLoadWithRequest={(req) =>
          req.url === "about:blank" || req.url.startsWith("data:text/html")
        }
        onLoadEnd={send}
        scrollEnabled={false}
        allowFileAccess={false}
        domStorageEnabled={false}
        setSupportMultipleWindows={false}
        style={{ backgroundColor: "transparent" }}
      />
    </View>
  );
}
