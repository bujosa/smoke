
import { Svg as __ae_SolidSvg, Path as __ae_SolidPath } from "react-native-svg";
import { PanResponder as __ae_Pan } from "react-native";

function __ae_Solid({kind="crystal", speed=18, particles=72, paused=false, alt}: {
  kind?: string; speed?: number; particles?: number; paused?: boolean; alt?: string
}) {
  const reduced = React.useSyncExternalStore(__ae_watchMotion, () => __ae_reduced);
  const state = React.useMemo(() => __ae_solidState(), []);
  const [, draw] = React.useReducer((x: number) => x+1, 0);
  const stopped = paused || reduced !== false;
  const lastKind = React.useRef(kind);
  useEffect(() => {
    if (!stopped && kind !== lastKind.current) state.velocity = 4;
    lastKind.current = kind;
  }, [state,stopped,kind]);
  const pan = React.useMemo(() => {
    let x=0, y=0, time=0;
    return __ae_Pan.create({
      onMoveShouldSetPanResponder: (_,g) => Math.abs(g.dx)>4 || Math.abs(g.dy)>4,
      onPanResponderGrant: () => {
        x=y=0; time=Date.now(); state.dragging=true; state.velocity=0;
      },
      onPanResponderMove: (_,g) => {
        const now = Date.now();
        __ae_turn(state,g.dx-x,g.dy-y,now-time);
        x=g.dx; y=g.dy; time=now;
        draw();
      },
      onPanResponderRelease: () => {
        state.dragging=false;
        if (stopped || Date.now()-time>90) state.velocity=0;
      },
      onPanResponderTerminate: () => { state.dragging=false; state.velocity=0; }
    });
  }, [state,stopped]);
  useEffect(() => {
    if (stopped) { state.velocity=0; state.dragging=false; return; }
    let last = 0;
    function step(now: number) {
      if (now-last>=32) {
        __ae_step(state,last ? now-last : 0,speed);
        last=now;
        draw();
      }
      frame=requestAnimationFrame(step);
    }
    let frame=requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [state,stopped,speed]);
  return <View accessible accessibilityLabel={alt || kind} accessibilityRole="image" {...pan.panHandlers}
    style={{width:"100%",aspectRatio:800/510,backgroundColor:"#08172F",overflow:"hidden",borderRadius:20}}>
    <__ae_SolidSvg width="100%" height="100%" viewBox="0 0 800 510">
      {__ae_solidFrame(state,kind,particles).map(({key,d,fill,stroke,opacity,width}) =>
        <__ae_SolidPath key={key} d={d} fill={fill === "none" ? "transparent" : fill} stroke={stroke === "none" ? "transparent" : stroke} opacity={opacity}
          strokeWidth={width} strokeLinecap="round" strokeLinejoin="round" />)}
    </__ae_SolidSvg>
  </View>;
}
