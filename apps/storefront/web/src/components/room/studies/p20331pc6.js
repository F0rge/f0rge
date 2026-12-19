import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";
import { finishChair as batch, topstitch } from "./dining.js";
import { cushion, fabric, finish, padded, perimeter, welt } from "./living.js";

const { sin, cos, PI, abs } = Math;

// P20331PC6. Dimensions follow the six component records. Extension is estimated.
export function main(k) {
  const root = k.group(), g = k.group(root);
  g.position.set(-1.6725, 0, -1.5075);
  const linen = fabric(k, "#dfdcd6"), frame = k.mat("fabric", "#dfdcd6");
  const dark = k.mat("matte", "#221f20"), nickel = k.mat("chrome", "#b7afa4");
  const foot = (part, x, z) => k.cylinder(part, dark, .034, .032, .046, [x, .023, z], 20);

  // The headrests lie flat when stowed. Each mitred panel is cut on the
  // room diagonal after reclining, including the piping around the face.
  function panel(part, width, height, depth, at, tilt, miter = false) {
    const radius = Math.min(.048, height * .44, depth * .44);
    const flat = depth > height;
    const tucked = height > .28 && height < .5;
    function fill(p) {
      const u = 2 * p.x / width, v = 2 * p.y / height, t = 2 * p.z / depth;
      const front = Math.max(0, t);
      if (tucked) p.y *= 1 - .55 * front * Math.exp(-((p.y / .034) ** 2));
      const pull = tucked ? Math.exp(-6000 * p.y ** 2) * (1 - T.MathUtils.smoothstep(abs(u), .57, .81)) : 0;
      const fold = .5 + .5 * sin(21 * u + 3 * v + 5 * t + width + 1.5 * cos(6 * u + at[2]));
      const crease = fold ** 4 * (pull + v ** 8) * front;
      const load = flat && depth > .5 && height > .1 ? Math.exp(-(((t + .54) / .32) ** 2)) * (1 - u * u) : 0;
      p.z += front * (.021 * (1 - u * u) * (1 - v * v) - .015 * pull - .0045 * crease);
      p.y += Math.max(0, v) * (flat ? .014 : .006) * (1 - u * u) * (1 - t * t);
      if (flat) p.y -= Math.max(0, v) * (.009 * load + .003 * fold ** 4 * (u ** 8 + t ** 8));
      if (miter) p.x += (at[2] + p.z * cos(tilt) + p.y * sin(tilt)) * (.5 - p.x / width);
      return 1 - .33 * pull * front - .13 * crease - .2 * u ** 8 - .22 * load
        - .21 * Math.max(0, -v) ** 4 - .15 * Math.max(0, -t) ** 4;
    }
    const grid = [miter ? 26 : 16, tucked ? 18 : 6, flat ? 12 : 4];
    const geo = padded([width, height, depth], radius, grid, fill);
    const mesh = k.mesh(part, linen, geo, at);
    mesh.rotation.x = tilt;
    if (height > .5) return;
    if (tucked) {
      // Sample the same centre row as the cover, stopping short of the rolled ends.
      const count = grid[0] - 4;
      const seam = Array.from({ length: count + 1 }, (_, i) => {
        const p = new T.Vector3((width - 2 * radius) * (i - count / 2) / grid[0], 0, depth / 2);
        fill(p);
        return p.toArray();
      });
      topstitch(k, mesh, k.mat("linen", "#aaa297"), seam, .00072).castShadow = false;
    }
    const loop = perimeter(width, flat ? depth : height, radius, (x, y) => {
      const p = flat ? new T.Vector3(x, height / 2 - radius, y) : new T.Vector3(x, y, depth / 2 - radius);
      fill(p);
      return p;
    });
    welt(k, mesh, linen, loop, .00165, true);
  }

  // The clipped corner pad meets the back structures on their inner faces.
  const outline = new T.Shape();
  outline.moveTo(.276, .276);
  for (const [x, z] of [[1.33,.276], [1.33,1.036], [1.036,1.33], [.276,1.33]]) outline.lineTo(x, z);
  outline.closePath();
  const base = new T.ExtrudeGeometry(outline, {
    depth: .355, bevelSize: .043, bevelThickness: .043, bevelSegments: 6,
  }).rotateX(PI / 2);
  base.deleteAttribute("normal");
  const corner = finish(mergeVertices(base), p => 1 - .27 * Math.exp(-p.x * 2 - p.z * 2)
    - .23 * Math.max(0, -p.y / .398) ** 4);
  k.mesh(g, linen, corner, [0,.44,0]);
  for (const [x,z] of [[.08,.08],[1.3,.08],[.08,1.3],[1.29,.98],[.98,1.29]]) foot(g,x,z);
  welt(k, g, linen, [new T.Vector3(1.33,.25,1.097), new T.Vector3(1.097,.25,1.33)], .002);

  for (const left of [false, true]) {
    const row = k.group();
    const end = left ? 2.075 : 2.405;
    panel(row, 1.371, .61, .266, [.6875,.347,.134], 0, true);
    panel(row, 1.371, .325, .242, [.6875,.558,.293], -.29, true);
    panel(row, 1.371, .118, .346, [.6875,.705,.175], -.025, true);
    for (const x of [1.725, end + .35]) {
      const reclined = x > 2.075;
      const part = k.group(row);
      part.position.x = x;
      for (const a of [-.277,.277]) for (const z of [.08,.95]) foot(part,a,z);
      k.box(part,frame,[.696,.605,.278],[0,.344,.14],.032);
      if (reclined) {
        k.box(part,dark,[.625,.242,.768],[0,.166,.642],.025);
        panel(part,.697,.19,.812,[0,.376,.687],0);
        panel(part,.696,.358,.227,[0,.598,.352],-.43);
        panel(part,.694,.251,.158,[0,.853,.23],-.43);
        panel(part,.692,.404,.105,[0,.318,1.21],-.756);
        for (const dx of [-.266,.266]) {
          // The two links terminate inside the footboard at different heights.
          k.rod(part,dark,[dx,.11,.953],[dx,.31,1.184],.016);
          k.rod(part,dark,[dx,.284,.956],[dx,.188,1.271],.016);
        }
        welt(k, part, linen, [new T.Vector3(-.3,.344,.001), new T.Vector3(.3,.344,.001)]);
      } else {
        panel(part,.697,.437,.828,[0,.261,.62],0);
        panel(part,.696,.325,.242,[0,.558,.293],-.29);
        panel(part,.694,.118,.36,[0,.705,.178],-.025);
      }
    }
    const arm = end + .82;
    for (const z of [.08,.955]) foot(row,arm,z);
    k.box(row,frame,[.238,.613,1.044],[arm,.35,.525],.042);
    panel(row,.236,.035,1.03,[arm,.645,.525],0);
    k.box(row,dark,[.004,.012,.482],[arm+.119,.34,.525],.0018);
    k.box(row,nickel,[.012,.037,.087],[arm-.119,.561,.763],.005);
    for (const z of [.747,.779]) k.cylinder(row,dark,.007,.007,.005,[arm-.127,.561,z],16).rotation.z = PI / 2;
    // Batch before mirroring so Three can still reverse winding on the
    // left row. Keep the two rows separate for framing the L-shaped seat.
    batch(k, row);
    if (left) {
      row.rotation.y = PI / 2;
      row.scale.x = -1;
    }
    g.add(row);
  }

  const consoleUnit = k.group();
  for (const x of [-.105,.105]) for (const z of [.074,.96]) foot(consoleUnit,x,z);
  k.box(consoleUnit,frame,[.326,.409,1.042],[0,.248,.523],.038);
  k.box(consoleUnit,frame,[.327,.307,.29],[0,.505,.147],.041);
  k.box(consoleUnit,frame,[.326,.114,.462],[0,.46,.509],.035);
  panel(consoleUnit,.32,.08,.431,[0,.552,.511],0);

  // Recess the wells in the console top so the rim, liner and base are
  // visible at different angles when the camera drops to seat height.
  const tray = new T.Shape();
  for (let i = 0; i < 4; i++) {
    const x = i === 0 || i === 3 ? .134 : -.134;
    const z = i < 2 ? .134 : -.134;
    tray.absarc(x,z,.021,i * PI / 2,(i + 1) * PI / 2);
  }
  tray.closePath();
  for (const x of [-.076,.076]) {
    const hole = new T.Path();
    hole.absarc(x,-.027,.051,0,2 * PI,true);
    tray.holes.push(hole);
    const ring = [[.046,.467],[.046,.525],[.054,.526],[.054,.53],[.052,.532],
      [.045,.532],[.044,.529],[.044,.467],[.046,.467]];
    k.mesh(consoleUnit,nickel,new T.LatheGeometry(ring.map(([r,y]) => new T.Vector2(r,y)),48),[x,0,.915]);
    k.cylinder(consoleUnit,dark,.045,.045,.021,[x,.459,.915],48);
    // Recessed anti-slip insert, clear of the polished wall.
    k.cylinder(consoleUnit,dark,.039,.041,.002,[x,.4705,.915],48);
    k.cylinder(consoleUnit,nickel,.043,.043,.001,[x,.4698,.915],48);
  }
  const cover = new T.ExtrudeGeometry(tray, {
    depth: .066, bevelSize: .004, bevelThickness: .005, bevelSegments: 3, curveSegments: 20,
  }).rotateX(-PI / 2);
  k.mesh(consoleUnit,frame,cover,[0,.456,.888]);
  const edging = perimeter(.318,.318,.025,(x,z) => new T.Vector3(x,.518,z + .888));
  welt(k,consoleUnit,linen,edging,.0017,true);
  k.cylinder(consoleUnit,nickel,.048,.048,.004,[0,.528,.801]);
  g.add(batch(k, consoleUnit));
  consoleUnit.position.x = 2.24;
  return root;
}

// P62674. The grey woven shell continues around both arms in a single sweep.
export function accent(k) {
  const g = k.group(), cloth = fabric(k, "#989590");
  k.cylinder(g,k.mat("matte","#302e2d"),.272,.272,.017,[0,.0085,.103]);
  k.cylinder(g,k.mat("metal","#c2b9ae"),.308,.308,.027,[0,.029,.103],80);

  // Extend the rear of the seat inside the barrel. A second UV island at
  // the lip lets the top weave run straight across the dome.
  const profile = [[0,.039],[.299,.039],[.318,.05],[.328,.078],[.337,.319],[.335,.363],
    [.329,.384],[.3289,.3841],[.311,.41],[.271,.434],[.191,.451],[.106,.46],[0,.463]];
  function seatPoint(p) {
    if (p.z < 0) p.z *= 1.33;
    p.z += .103;
    return p;
  }
  const seat = new T.LatheGeometry(profile.map(([r,y]) => new T.Vector2(r,y)),96);
  k.mesh(g,cloth,finish(seat,(p,i,uv) => {
    seatPoint(p);
    if (p.y > .38405) uv.setXY(i,p.x,p.z);
    else uv.setXY(i,uv.getX(i) * 2.42,p.y);
    return 1 - .33 * Math.max(0, .13 - p.z) * 2.2 - .22 * Math.max(0, 1 - p.y / .21);
  }));
  const rim = Array.from({length:96},(_,i) => {
    const a = i * PI / 48;
    return seatPoint(new T.Vector3(.329 * sin(a), .384, .329 * cos(a)));
  });
  welt(k,g,cloth,rim,.0025,true);
  function wrap(p) {
    const a = T.MathUtils.clamp(p.x / .383, -PI / 2, PI / 2);
    const v = p.y / .277, t = p.z / .057;
    const gather = sin(39 * a + v * 4) * cos(17 * a - 3 * v) * v ** 8;
    const seam = Math.exp(-(((abs(p.z) - .019) / .009) ** 2));
    const contact = Math.exp(-((a / .7) ** 2)) * Math.max(0, t);
    const r = .376 - p.z + .007 * (1 - v * v) + .0025 * gather;
    p.y += .372 + .006 * v * (1 - t * t) + .0024 * gather - .002 * seam * v;
    p.z = -r * cos(a) + abs(p.x - .383 * a);
    p.x = r * sin(a);
    return .99 - .14 * t - .22 * contact - .15 * seam * v ** 8 - .23 * Math.max(0, -v) ** 3;
  }
  const barrel = padded([1.564,.554,.114],.036,[86,12,4],wrap);
  k.mesh(g,cloth,barrel);
  for (const z of [-.019,.019]) {
    const path = perimeter(1.564,.554,.036,(x,y) => {
      const p = new T.Vector3(x,y,z);
      wrap(p);
      return p;
    });
    welt(k,g,cloth,path,.0023,true);
  }
  cushion(k,g,cloth,[.539,.424,.145],[0,.607,-.174],[-.235,.01,-.016],.035);
  return g;
}
