
// Shared by SVG in WebKit and react-native-svg. Positive z faces the camera.
const __ae_phi = (1 + Math.sqrt(5)) / 2;
// A ring whose axis is y. `ring` is the distance from the axis to the middle of
// the tube and `radius` is the half thickness of the tube. Outward faces wind
// like the other meshes.
function __ae_torus(around, tube, ring, radius) {
  const vertices = new Array(), faces = new Array();
  for (let i=0; i<around; i++) {
    const a = 2*Math.PI*i/around, next = (i+1)%around*tube;
    for (let j=0; j<tube; j++) {
      const b = 2*Math.PI*j/tube, r = ring + radius*Math.cos(b), up = (j+1)%tube;
      vertices.push([r*Math.cos(a), radius*Math.sin(b), r*Math.sin(a)]);
      faces.push([i*tube+j, i*tube+up, next+up, next+j]);
    }
  }
  return {vertices, faces};
}
const __ae_meshes = {
  crystal: {
    vertices: [[-1,__ae_phi,0],[1,__ae_phi,0],[-1,-__ae_phi,0],[1,-__ae_phi,0],
      [0,-1,__ae_phi],[0,1,__ae_phi],[0,-1,-__ae_phi],[0,1,-__ae_phi],
      [__ae_phi,0,-1],[__ae_phi,0,1],[-__ae_phi,0,-1],[-__ae_phi,0,1]],
    faces: [[0,11,5],[0,5,1],[0,1,7],[0,7,10],[0,10,11],[1,5,9],[5,11,4],[11,10,2],
      [10,7,6],[7,1,8],[3,9,4],[3,4,2],[3,2,6],[3,6,8],[3,8,9],[4,9,5],[2,4,11],[6,2,10],[8,6,7],[9,8,1]]
  },
  cube: {
    vertices: [[-1,-1,-1],[1,-1,-1],[1,1,-1],[-1,1,-1],[-1,-1,1],[1,-1,1],[1,1,1],[-1,1,1]],
    faces: [[0,3,2,1],[4,5,6,7],[1,2,6,5],[0,4,7,3],[3,7,6,2],[0,1,5,4]]
  },
  diamond: {
    vertices: [[0,2.1,0],[1.7,0,0],[0,0,1.7],[-1.7,0,0],[0,0,-1.7],[0,-2.1,0]],
    faces: [[0,2,1],[0,3,2],[0,4,3],[0,1,4],[5,1,2],[5,2,3],[5,3,4],[5,4,1]]
  },
  torus: __ae_torus(18, 8, 1.42, 0.64)
};
function __ae_solidState() {
  return { yaw: 0.62, pitch: -0.34, velocity: 0, elapsed: 0, dragging: false };
}
function __ae_turn(s, dx, dy, dt) {
  s.yaw += dx * 0.009;
  s.pitch = Math.max(-1.5, Math.min(1.5, s.pitch + dy * 0.009));
  s.velocity = Math.max(-8, Math.min(8, 9 * dx / Math.max(8, dt)));
}
function __ae_step(s, dt, speed) {
  const t = Math.min(0.08, Math.max(0, dt / 1000));
  s.elapsed += t;
  if (s.dragging) return;
  // Integrate exponential drag so a slow display has the same stopping distance.
  const decay = Math.exp(-3.6 * t);
  s.yaw += s.velocity * (1 - decay) / 3.6 + Math.max(-180, Math.min(180, speed)) * Math.PI * t / 180;
  s.velocity *= decay;
}
function __ae_solidFrame(s, kind, particles) {
  const mesh = kind === "cube" ? __ae_meshes.cube : kind === "diamond" ? __ae_meshes.diamond
    : kind === "torus" ? __ae_meshes.torus : __ae_meshes.crystal;
  const cy = Math.cos(s.yaw), sy = Math.sin(s.yaw), cp = Math.cos(s.pitch), sp = Math.sin(s.pitch);
  const rotated = mesh.vertices.map(([x,y,z]) => {
    const depth = z * cy - x * sy;
    return [x * cy + z * sy, y * cp - depth * sp, y * sp + depth * cp];
  });
  const point = (x, y) => x.toFixed(1) + " " + y.toFixed(1);
  const projected = rotated.map(([x,y,z]) => point(400 + 708*x/(8-z), 255 - 708*y/(8-z)));
  const paths = new Array();
  let group="sky", index=0;
  function layer(d, fill, stroke = "none", opacity = 1, width = 1) {
    paths.push({key:group + index++,d,fill,stroke,opacity,width});
  }
  for (let i=0; i<8; i++) {
    const r = 298-i*24;
    layer("M" + (400-r) + " 255a" + r + " " + r + " 0 1 0 " + (2*r) + " 0a" + r + " " + r + " 0 1 0 " + (-2*r) + " 0", "#148295", "none", 0.045);
  }
  let stars = "";
  for (let i=1;i<=89;i++) stars += "M"+point((i*173.7)%790+5, (i*i*73.27)%496+7)+"h1";
  layer(stars, "none", "#A7DCFA", .48, 1.8);
  layer("M25 47V25H47M753 25H775V47M25 463V485H47M753 485H775V463","none","#B3E6F7",.45,2);
  const count = Math.max(0, Math.min(160, Math.trunc(particles)));
  function orbit(front) {
    group=front ? "near" : "far";
    index=0;
    let sparks = "", motes = "", trail = "";
    for (let i=0;i<count;i++) {
      const a = i * 2.39996 + s.elapsed * (.54 + .11 * Math.sin(23*i));
      const r = 309 + 32*Math.sin(i*17);
      const z = Math.sin(a);
      if ((z > 0) !== front) continue;
      const x = r*Math.cos(a);
      const y = 255 - .23*x + 88*z + 22*Math.sin(i*31);
      const p = "M"+point(400+x, y);
      if (i%7) motes += p+"h.2";
      else sparks += p+"m-5 0q5 0 5 -6q0 6 5 6q-5 0 -5 6q0 -6 -5 -6Z";
      trail += p+"l"+point(12*z, -2.76*z-3.3*Math.cos(a));
    }
    if (!count) return;
    layer(front ? "M91 326C91 443 709 301 709 184" : "M91 326C91 209 709 67 709 184","none","#81DBE9",.4);
    layer(trail, "none", "#64FBDF", .42, 1.5);
    layer(motes, "none", "#B2FFF2", .9, front ? 4.3 : 2.7);
    layer(sparks, "#FFE5A4");
  }
  orbit(false);
  group="mesh"; index=0;
  const palette = ["#1D2061","#2F328E","#3553B6","#257ACC","#14A3BA","#24C6B3","#72E4C1","#AEF9DB","#EEFFF2"];
  const visible = new Array();
  for (const face of mesh.faces) {
    const [a,b,c] = face.map(i => rotated[i]);
    const u = b.map((n,i) => n-a[i]), v = c.map((n,i) => n-a[i]);
    const x = u[1]*v[2]-u[2]*v[1], y = u[2]*v[0]-u[0]*v[2], z = u[0]*v[1]-u[1]*v[0];
    if ((8-a[2])*z - x*a[0] - y*a[1] <= 0) continue;
    const light = (-.56*x + .76*y + .32*z) / Math.hypot(x,y,z);
    const color = palette[Math.max(0, Math.min(8, Math.round(3.6+4.5*light)))];
    // Mean squared distance from the camera to the corners of the face.
    const far = face.reduce((sum,i) => sum + rotated[i][0]**2 + rotated[i][1]**2 + (8-rotated[i][2])**2, 0) / face.length;
    visible.push({far, order: visible.length, color, d: "M"+face.map(i => projected[i]).join("L")+"Z"});
  }
  // Nearer faces of a ring cover farther ones. Convex meshes keep their order.
  if (mesh === __ae_meshes.torus) visible.sort((p,q) => q.far-p.far || p.order-q.order);
  for (const {d,color} of visible) layer(d, color, "#B9FFF0", 1, 1.35);
  orbit(true);
  return paths;
}
