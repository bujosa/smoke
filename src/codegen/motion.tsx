
import { Animated, Easing } from "react-native";

// Interpolate a linear clock so stopping and resuming also preserves easing.
function __ae_motionStyle(clock: Animated.Value, effect: string, amount: number): React.ComponentProps<typeof Animated.View>["style"] {
  const inputRange = Array.from({length: 41}, (_, i) => i / 40);
  const wave = inputRange.map(t => (1 - Math.cos(2 * Math.PI * t)) / 2);
  const entry = inputRange.map(t => 1 - (1 - t) ** 4);
  const move = (outputRange: number[]) => clock.interpolate<number>({inputRange, outputRange});
  switch (effect) {
    case "float": return { transform: [{translateY: move(wave.map(t => -t * amount))}] };
    case "drift": return { transform: [{translateX: move(wave.map(t => t * amount))}] };
    case "sway": return { transform: [{rotate: clock.interpolate<string>({inputRange, outputRange: wave.map(t => (t * amount) + "deg")})}] };
    case "spin": return { transform: [{rotate: clock.interpolate<string>({inputRange: [0, 1], outputRange: ["0deg", "360deg"]})}] };
    case "breathe": return { transform: [{scale: move(wave.map(t => 1 + t * Math.max(-.99, amount / 100)))}] };
    case "twinkle": return { opacity: move(wave.map(t => 1 - .82 * t)) };
    case "bounce": return { transform: [{translateY: move(__ae_bounce.map(t => (t - 1) * amount))}] };
    case "spring": return { transform: [{translateY: move(__ae_spring.map(t => (1 - t) * amount))}] };
    case "flip": return { opacity: move(entry.map(v => .3+.7*v)), transform: [{ perspective: 900 }, {rotateY: clock.interpolate<string>({inputRange, outputRange: entry.map(t => ((t - 1) * 58) + "deg")})}] };
    case "fade": return { opacity: move(entry) };
    case "pop": return { opacity: move(entry), transform: [{scale: move(inputRange.map(t =>
      1 + .18 * (t - 1) ** 2 * (4 * (t - 1) + 3)))}] };
    default: {
      const shift = move(entry.map(t => amount * (1 - t)));
      return effect === "slide" ? { opacity: move(entry), transform: [{translateX: shift}] }
        : { opacity: move(entry), transform: [{translateY: shift}] };
    }
  }
}

function __ae_Motion({children, ...props}: React.PropsWithChildren<{
  effect?: string; duration?: number; delay?: number; amount?: number; paused?: boolean
}>) {
  const reduced = React.useSyncExternalStore(__ae_watchMotion, () => __ae_reduced);
  const scene = React.useContext(__ae_sceneBox);
  const {effect, duration, amount, delay, paused, loop} = __ae_motionOptions(props);
  const clock = React.useMemo(() => new Animated.Value(0), [effect, duration, delay, reduced]);
  const style = React.useMemo(() => __ae_motionStyle(clock, effect, amount), [clock, effect, amount]);
  const wait = React.useMemo(() => ({remaining: delay}), [clock, delay]);

  useEffect(() => {
    if (reduced !== false || paused) return;
    let cancelled = false;
    let animation: Animated.CompositeAnimation | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const startTime = Date.now();
    const timing = (ms: number) => Animated.timing(clock, {
      toValue: 1, duration: Math.max(1, ms), easing: Easing.linear, useNativeDriver: true, isInteraction: false
    });
    const cycle = () => {
      if (cancelled) return;
      clock.setValue(0);
      animation = Animated.loop(timing(duration));
      animation.start();
    };
    const run = () => {
      wait.remaining = 0;
      clock.stopAnimation(progress => {
        if (cancelled) return;
        if (loop && (progress <= 0 || progress >= 1)) return cycle();
        if (progress >= 1) return;
        animation = timing(duration * (1 - progress));
        animation.start(({finished}) => { if (finished && loop) cycle(); });
      });
    };
    if (wait.remaining) timer = setTimeout(run, wait.remaining);
    else run();
    return () => {
      cancelled = true;
      if (timer != null) clearTimeout(timer);
      wait.remaining = Math.max(0, wait.remaining - (Date.now() - startTime));
      animation?.stop();
    };
  }, [clock, duration, paused, loop, reduced, wait]);

  return <Animated.View style={[scene ? StyleSheet.absoluteFill : null, reduced === false ? style : null]}>
    {__ae_layers(children, scene, true)}
  </Animated.View>;
}
