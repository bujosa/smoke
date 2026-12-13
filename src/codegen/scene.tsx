
import { Svg as __ae_Svg, Path as __ae_Path, Defs as __ae_Defs, LinearGradient as __ae_Gradient, Stop as __ae_Stop } from "react-native-svg";

function __ae_Scene({children, alt, ...dims}: React.PropsWithChildren<{width?: number; height?: number; alt?: string}>) {
  const {viewBox, ratio} = __ae_sceneSize(dims);
  return <View accessible={!!alt} accessibilityRole="image" accessibilityLabel={alt}
    style={{width: "100%", aspectRatio: ratio, overflow: "hidden", borderRadius: 20}}>
    <__ae_sceneBox.Provider value={viewBox}>
      {__ae_layers(children, viewBox)}
    </__ae_sceneBox.Provider>
  </View>;
}

// Adjacent paths share one native surface. Each moving group has its own
// surface so Animated can transform it without redrawing its paths per frame.
function __ae_layers(children: React.ReactNode, box: string, moving = false) {
  if (!box) return children;
  // Native SVG clips at its own viewport. Let paths extend a little past
  // the moving surface and clip just once at the stationary scene edge.
  const [, , width, height] = box.split(" ").map(Number);
  const viewBox = moving
    ? [-width * .15, -height * .15, width * 1.3, height * 1.3].join(" ")
    : box;
  const bounds = moving
    ? {top: "-15%", left: "-15%", right: "-15%", bottom: "-15%"} as const
    : null;
  const layers: React.ReactNode[] = [];
  let paths: React.ReactNode[] = [];
  const flush = () => {
    if (!paths.length) return;
    layers.push(<View key={"paths-" + layers.length} pointerEvents="none" style={[StyleSheet.absoluteFill, bounds]}>
      <__ae_Svg viewBox={viewBox} preserveAspectRatio="none" width="100%" height="100%">
        {paths}
      </__ae_Svg>
    </View>);
    paths = [];
  };
  const visit = (nodes: React.ReactNode) => React.Children.forEach(nodes, child => {
    if (React.isValidElement<{children?: React.ReactNode}>(child) && child.type === React.Fragment) {
      visit(child.props.children);
    } else if (React.isValidElement<__ae_ShapeProps>(child) && child.type === __ae_Shape) {
      paths.push(<__ae_Drawing key={child.key ?? paths.length} {...child.props}/>);
    } else if (child != null) {
      flush();
      layers.push(child);
    }
  });
  visit(children);
  flush();
  return React.Children.toArray(layers);
}

type __ae_ShapeProps = {path: string; fill?: string; end?: string; opacity?: number; stroke?: string; weight?: number};

function __ae_Shape(props: __ae_ShapeProps) {
  const box = React.useContext(__ae_sceneBox);
  return <__ae_Svg viewBox={box || "0 0 1000 1000"} width="100%" height="100%"
      style={box ? StyleSheet.absoluteFill : {aspectRatio: 1}}>
    <__ae_Drawing {...props}/>
  </__ae_Svg>;
}

function __ae_Drawing(props: __ae_ShapeProps) {
  const p = __ae_paint(props);
  const id = "paint" + React.useId().replace(/[^a-zA-Z0-9]/g, "");
  const gradient = p.end !== "none" && p.fill !== "none";
  return <>
    {gradient && <__ae_Defs>
      <__ae_Gradient id={id} x1="0%" y1="0%" x2="0%" y2="100%">
        <__ae_Stop offset="0%" stopColor={p.fill}/>
        <__ae_Stop offset="100%" stopColor={p.end}/>
      </__ae_Gradient>
    </__ae_Defs>}
    <__ae_Path d={p.d} fill={gradient ? "url(#" + id + ")" : p.fill} opacity={p.opacity}
      stroke={p.stroke} strokeWidth={p.weight} strokeLinecap="round" strokeLinejoin="round"/>
  </>;
}
