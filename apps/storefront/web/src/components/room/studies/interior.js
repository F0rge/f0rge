import * as T from "three";

const palettes = {
  linen: ["#e6dccd", "#b29570", "#cfc2ae", "#74543f", "#975a3c"],
  slate: ["#777e80", "#957866", "#d9d4c9", "#413127", "#ad8959"],
  moss: ["#9d9e8d", "#a38a6e", "#c8bcaa", "#694937", "#7c4930"],
  clay: ["#cfac95", "#856855", "#d7c6ab", "#432f28", "#904a33"],
  cocoa: ["#927d70", "#b49a7e", "#e0d9ce", "#53382d", "#855f3e"],
};

function painting(k, wall, x, y, width, height, palette, seed) {
  const [, , rug, timber, accent] = palette;
  const canvas = document.createElement("canvas");
  canvas.width = 1024;
  canvas.height = 1024;
  const c = canvas.getContext("2d");
  c.fillStyle = "#ebe5d7";
  c.fillRect(0, 0, 1024, 1024);
  const tones = [rug, accent, timber, "#302c27", "#b99b6f", "#f7eddc"];
  for (let i = 0; i < 6; i++) {
    c.save();
    c.translate(512 + 401 * Math.cos(seed + i), 525 + 300 * Math.sin(seed * i));
    c.rotate(seed + .8 * i);
    c.fillStyle = tones[(i + seed) % tones.length];
    c.beginPath();
    c.moveTo(-305, -168);
    c.bezierCurveTo(219, -565, 460, -132, 307, 74);
    c.bezierCurveTo(45, 193, -74, 335, -305, -168);
    c.fill();
    c.restore();
  }
  c.strokeStyle = "#fcf4dd";
  c.lineWidth = 3;
  c.beginPath();
  c.moveTo(0, 512);
  c.bezierCurveTo(760, -622, 230, 1510, 1024, 622);
  c.stroke();
  const map = new T.CanvasTexture(canvas);
  map.colorSpace = T.SRGBColorSpace;
  k.box(wall, k.mat("wood", timber), [width + .042, height + .042, .058], [x, y, .056], .006);
  k.mesh(wall, new T.MeshStandardMaterial({ map }), new T.PlaneGeometry(width, height), [x, y, .088]);
}

// A diffuse horizon with several ridgelines beyond the glazing.
function landscape(warm) {
  const canvas = document.createElement("canvas");
  canvas.width = 2048;
  canvas.height = 1024;
  const c = canvas.getContext("2d");
  const sky = c.createLinearGradient(0, 0, 0, 960);
  sky.addColorStop(0, warm ? "#edbe92" : "#b3cad6");
  sky.addColorStop(.6, "#fff9e9");
  sky.addColorStop(1, "#f7e6c6");
  c.fillStyle = sky;
  c.fillRect(0, 0, 2048, 1024);
  for (let j = 0; j < 5; j++) {
    c.fillStyle = ["#c4c6bf", "#b0b7ad", "#9aa28f", "#747c63", "#535c48"][j];
    c.beginPath();
    c.moveTo(0, 1024);
    for (let x = 0; x <= 2048; x++) {
      const t = x / 1024 + j;
      const ridge = 63 * Math.sin(4 * t) + 32 * Math.sin(12 * t) + 11 * Math.sin(t * 43);
      c.lineTo(x, 512 + 87 * j + ridge + .7 * j * Math.cos(1700 * t) + 1.5 * Math.sin(1000 * t));
    }
    c.lineTo(2048, 1024);
    c.fill();
  }
  // Out-of-focus canopy against the more distant hills outside the room.
  let state = 701;
  const random = () => {
    state = Math.imul(1664525, state) + 1013904223 >>> 0;
    return state / 4294967296;
  };
  c.globalAlpha = .25;
  const foliage = ["#343f2f","#52604b","#889273","#b3be8a","#f9f2d3","#c9d2a7"];
  for (let j = 0; j < 80; j++) {
    const x = random() * 2048;
    const y = 597 + 450 * random() - 115 * Math.cos(9 * x / 2048);
    for (let i = 0; i < 80; i++) {
      const v = random();
      c.fillStyle = foliage[Math.floor((1 - v) * 3 + random()*3)];
      c.beginPath();
      c.arc(x + 135 * (random() - .5), y + v * 137, 3 + random() * 19, 0, Math.PI * 2);
      c.fill();
    }
  }
  const map = new T.CanvasTexture(canvas);
  map.colorSpace = T.SRGBColorSpace;
  return new T.MeshBasicMaterial({ map, color: new T.Color(1.45, 1.36, 1.21) });
}

function drape(k, parent, x, height) {
  const geo = new T.PlaneGeometry(.94, height, 96, 12);
  const points = geo.attributes.position;
  for (let i = 0; i < points.count; i++) {
    const u = points.getX(i);
    const v = points.getY(i) / height;
    points.setX(i, u * (1 - .38 * v));
    points.setZ(i, .057 * Math.sin(u * 42 + v + Math.sin(u * 11)) + .014 * Math.cos(87 * u));
  }
  geo.computeVertexNormals();
  const fabric = k.mat("linen", "#e5d7c4");
  fabric.side = T.DoubleSide;
  k.mesh(parent, fabric, geo, [x, height / 2 + .01, .19]);
}

function windowWall(k, parent, span, height, view, sections) {
  const bronze = k.mat("metal", "#554438");
  const glass = k.mesh(parent, view, new T.PlaneGeometry(span + .5, height + .35), [0, height/2, -.09]);
  glass.castShadow = false;
  for (let i = 0; i <= sections; i++) {
    k.box(parent, bronze, [.046, height, .11], [span * (i / sections - .5), height/2, 0]);
  }
  for (const y of [.05, height - .58]) k.box(parent, bronze, [span, .055, .1], [0, y, 0]);
  for (const side of [-1,1]) {
    drape(k, parent, side * (span / 2 - .48), height - .03);
    if (sections !== 4) drape(k, parent, side * (span / 2 - 1.24), height - .03);
  }
  if (sections === 5) drape(k, parent, .04, height - .03);
}

function featureWall(k, parent, span, height, design, palette, seed) {
  const [plaster, , , timber] = palette;
  const wood = k.mat("wood", timber);
  const paint = k.mat("stone", plaster);
  k.box(parent, paint, [span, height, .12], [0, height/2, -.06]);
  k.box(parent, wood, [span, .083, .025], [0, .043, .014]);
  if (design.wall === "oak") {
    const side = seed % 2 ? 1 : -1;
    const length = span * .37;
    const pos = side * (span - length) / 2;
    k.box(parent, wood, [length, height, .06], [pos, height/2, .03]);
    for (let i = 0; i < 28; i++) {
      k.box(parent, wood, [length / 42, height, .042], [pos + (i - 13.5) * length / 28, height/2, .081], .004);
    }
    if (design.type !== "bed") painting(k, parent, -side * .68, 1.82, 1.56, 1.32, palette, seed);
  } else if (design.wall === "panels") {
    const width = (span - .6)/5;
    for (let i = -2; i < 3; i++) {
      for (const side of [-1, 1]) {
        k.box(parent, paint, [.024, height - .64, .022], [(i + .43 * side)*width, height/2, .015], .006);
        k.box(parent, paint, [width*.86, .024, .022], [i*width, height/2 + side*(height/2 - .32), .015], .006);
      }
    }
    if (design.type !== "bed") for (const side of [-1, 1]) painting(k, parent, side*.53, 1.85, .91, 1.32, palette, seed + side);
  } else {
    const arch = new T.Shape();
    arch.moveTo(-1.85, 0);
    arch.lineTo(-1.85, 1.22);
    arch.absarc(0, 1.22, 1.85, Math.PI, 0, true);
    arch.lineTo(1.85, 0);
    k.mesh(parent, k.mat("stone", palette[2]), new T.ShapeGeometry(arch, 48), [0,0,.005]);
    if (design.type !== "bed") painting(k, parent, 0, 1.74, 1.4, 1.35, palette, seed);
  }
  for (const side of [-1, 1]) {
    const x = side * span * .315;
    k.box(parent, k.mat("brass", "#b49360"), [.082, .74, .11], [x, 1.69, .128], .023);
    const lit = new T.MeshBasicMaterial({ color: new T.Color(2.5, 1.8, 1.02) });
    k.box(parent, lit, [.053, .63, .055], [x, 1.69, .196], .022);
  }
}

function floor(k, scene, span, palette, stone) {
  const [, oak] = palette;
  // Continue the flooring beyond the walls when the camera backs out on a
  // portrait display. Instance the boards rather than drawing each one.
  const extent = span * 3;
  k.box(scene, k.mat("matte", "#67584d"), [extent, .04, extent], [0, -.063, 0]);
  const rows = stone ? 8 : 32;
  const columns = stone ? 8 : 3;
  const d = span / rows, w = span / columns;
  const colours = [1, .95, .88, .97, .91].map((gain) => {
    const tone = new T.Color(stone ? "#d6c6af" : oak).multiplyScalar(gain);
    return k.mat(stone ? "marble" : "wood", "#" + tone.getHexString());
  });
  const transforms = colours.map(() => []);
  const plank = new T.Object3D();
  for (let j = -rows; j < rows * 2; j++) {
    for (let i = -columns; i < columns * 2; i++) {
      const offset = ((j + rows) % 3 - 1) * (stone ? 0 : .26);
      plank.scale.set(w - .002, .02, d - .002);
      plank.position.set((i + offset + .5)*w - span/2, -.031, (j + .5)*d - span/2);
      plank.updateMatrix();
      transforms[(13 * (i + columns) + (j + rows) * 7) % colours.length].push(plank.matrix.clone());
    }
  }
  const geo = new T.BoxGeometry();
  for (const [i, matrices] of transforms.entries()) {
    const boards = new T.InstancedMesh(geo, colours[i], matrices.length);
    matrices.forEach((matrix,index) => boards.setMatrixAt(index, matrix));
    boards.receiveShadow = true;
    scene.add(boards);
  }
}

function rug(k, scene, width, depth, palette, oval) {
  const [, , wool] = palette;
  const border = k.mat("linen", "#" + new T.Color(wool).multiplyScalar(.69).getHexString());
  const pile = k.mat("fabric", wool);
  for (const [inset, y, material] of [[0, -.015, pile], [.084, -.013, border], [.102, -.011, pile], [.133, -.009, border], [.139, -.007, pile]]) {
    if (oval) {
      const disc = k.cylinder(scene, material, .5, .5, .013, [0, y, 0], 128);
      disc.scale.set(width - inset * 2, 1, depth - inset * 2);
    } else {
      k.box(scene, material, [width - inset * 2, .013, depth - inset * 2], [0, y, 0]);
    }
  }
}

// A turned ceramic vessel with olive branches, tucked against the wall.
// Decorative elements never create catalogue links.
function branches(k, parent, x, z, seed) {
  const vessel = k.group(parent);
  vessel.position.set(x, 0, z);
  const clay = k.mat("ceramic", seed % 2 ? "#b49376" : "#dfd6c6");
  const profile = [[0,0],[.15,0],[.19,.07],[.224,.21],[.21,.32],[.175,.376],
    [.103,.42],[.096,.45],[.096,.51],[.082,.51],[.079,.41],[.07,.26],[0,.26]];
  k.mesh(vessel, clay, new T.LatheGeometry(profile.map(([r,y]) => new T.Vector2(r,y)), 48));
  const twig = k.mat("wood","#463426");
  const leaves = new T.InstancedMesh(new T.SphereGeometry(1,10,6),
    k.mat("linen","#51563a"), 126);
  const leaf = new T.Object3D();
  let n = 0;
  for (let i = -3; i <= 3; i++) {
    const end = [.156 * i, 1.43 + .26 * Math.cos(i * 5 + seed), .18 * Math.sin(i*3.7)];
    k.pipe(vessel, twig, [[0,.34,0],[.013*i,.59,0],[end[0]*.63,1,end[2]*.74],end], .006);
    for (let j = 0; j < 18; j++) {
      const t = .14 + .86 * j/17;
      const a = i * 2.37 + j * 2.72;
      leaf.position.set(end[0]*t + Math.sin(a)*.042, .74 + t*(end[1]-.74), end[2]*t + Math.cos(a)*.043);
      leaf.scale.set(.023,.078,.007);
      leaf.rotation.set(.91,a,.16);
      leaf.updateMatrix();
      leaves.setMatrixAt(n++,leaf.matrix);
    }
  }
  leaves.castShadow = true;
  vessel.add(leaves);
}

function pendants(k, parent, x, height, count, seed) {
  const brass = k.mat("brass", "#b9935f");
  const opal = new T.MeshStandardMaterial({ color: "#fff7e2", emissive: "#ffdda9", emissiveIntensity: 1.7 });
  for (let i = 0; i < count; i++) {
    const pos = x + (i - (count - 1) * .5) * .33;
    const y = 2.17 + .23 * Math.sin(seed + i * 2);
    const radius = .22 + (i % 2) * .09;
    k.rod(parent, brass, [pos, height, 0], [pos, y, 0], .006);
    k.cylinder(parent, brass, .037, .037, .14, [pos, y + radius*.5, 0]);
    k.ball(parent, opal, [radius,radius,radius], [pos, y, 0]);
  }
}

// Cut away only the near walls as the camera moves beyond the room.
export function interior(k, scene, design, size) {
  const seed = Number(design.sku.slice(1,6));
  const palette = palettes[design.scheme];
  const dining = design.type === "dining" || design.type === "round";
  const span = Math.max(8, size.x + 4.1);
  const height = design.wall === "arch" ? 4.12 : 3.65;
  const side = seed % 2 ? 1 : -1;
  const walls = [];
  const horizon = landscape(design.scheme === "clay" || design.scheme === "cocoa");
  const back = dining ? -3.2 : -size.z / 2 - .58;
  for (let i = 0; i < 4; i++) {
    const wall = k.group(scene);
    wall.rotation.y = Math.PI * i / 2;
    const normal = new T.Vector3(0,0,1).applyQuaternion(wall.quaternion);
    wall.position.copy(normal).multiplyScalar(i === 0 ? back : -span / 2);
    walls.push({ wall, normal });
    if (i === 0 && design.wall === "glazing") {
      windowWall(k, wall, span, height, horizon, 4 + seed % 3);
      // A low sill and timber screens flank the corner windows.
      k.box(wall, k.mat("stone", palette[2]), [span,.22,.11], [0,.11,.06]);
      for (const sign of [-1,1]) {
        const wood = k.mat("wood", palette[3]);
        for (let j = 0; j < 9; j++) {
          const slat = k.box(wall, wood, [.088,height,.06], [sign * (span/2 - j*.121 - .1),height/2,.32]);
          slat.rotation.y = sign * .57;
        }
      }
    }
    else if (i === 0) featureWall(k, wall, span, height, design, palette, seed);
    else if (i !== 2 || design.wall === "arch") windowWall(k, wall, span, height, horizon, 4 + seed % 3);
    else {
      k.box(wall, k.mat("stone", palette[0]), [span, height, .1], [0,height/2,-.05]);
      painting(k, wall, 0, 1.74, 2.6, 1.43, palette, seed + 3);
    }
    wall.traverse((part) => { part.castShadow = false; });
  }
  floor(k, scene, span + 1.5, palette, design.wall === "arch");
  rug(k, scene, Math.max(dining ? 4.25 : 3.72, size.x + .99),
    Math.max(3.2, size.z + 1.28), palette, design.type === "round");
  if (design.wall !== "arch" || design.type === "bed") {
    const vase = k.group(scene);
    branches(k, vase, -side * Math.max(size.x/2 + .48, 1.89), back + .57, seed);
    // Keep the decorative floor vessel attached to the near wall on cutaway.
    walls[0].wall.attach(vase);
  }
  const lights = k.group(scene);
  if (design.type === "bed") {
    for (const sign of [-1,1]) pendants(k, lights, sign * 1.5, height, 1, seed);
    lights.position.z = back + .94;
  } else if (dining) {
    pendants(k, lights, 0, height, 3 + seed % 3, seed);
  } else {
    pendants(k, lights, side * (size.x / 2 + .47), height, 2, seed);
    lights.position.z = back + 1.18;
  }
  const ceiling = k.box(scene, k.mat("stone","#f0e9df"), [span * 4, .04, span * 4], [0,height+.02,0]);
  ceiling.castShadow = false;
  const evening = design.scheme === "cocoa" || design.scheme === "slate";
  const sun = new T.DirectionalLight(evening ? 0xffe0b7 : 0xfff0de, evening ? 1.83 : 2.66);
  sun.position.set(side * 6, 5, 2.4);
  sun.castShadow = true;
  // A fixed bank of narrow transoms casts broken light from the window.
  // Its shadows are baked once so orbiting never changes the direction of light.
  const frame = new T.MeshBasicMaterial({ colorWrite: false, depthWrite: false });
  for (let i = -3; i <= 3 && (design.wall === "glazing" || design.wall === "panels"); i++) {
    const bar = k.box(scene, frame, [.034, .016, 24], [i * 1.62 + side * 4.65, 3.8, 0]);
    bar.rotation.y = .32;
  }
  if (evening) {
    for (const sign of [-1,1]) {
      const glow = new T.PointLight(0xffc484, 1.1, 3.15, 2);
      glow.position.set(sign * span * .315,1.64,back + .48);
      scene.add(glow);
    }
  }
  sun.shadow.mapSize.set(2048,2048);
  const reach = 4;
  Object.assign(sun.shadow.camera, { left: -reach, right: reach, top: reach, bottom: -reach, near: .5, far: 18 });
  sun.shadow.normalBias = .006;
  sun.shadow.bias = -.00012;
  sun.shadow.radius = 3;
  scene.add(sun, new T.HemisphereLight(0xfff9f4, 0xb9a890, .86));
  return (eye) => {
    for (const { wall, normal } of walls) {
      wall.visible = eye.dot(normal) > wall.position.dot(normal) + .38;
    }
    ceiling.visible = eye.y < height - .12;
    lights.visible = eye.y < (dining ? 2.41 : 3.2) && eye.z > -.4;
  };
}

// Broad, soft contact under the footprint complements the directional shadow.
export function contact(k, scene) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 256;
  const ctx = canvas.getContext("2d");
  const gradient = ctx.createRadialGradient(128,128,0,128,128,128);
  gradient.addColorStop(0,"#2c190ee0");
  gradient.addColorStop(.64,"#271b1175");
  gradient.addColorStop(1,"#271b1100");
  ctx.fillStyle = gradient;
  ctx.fillRect(0,0,256,256);
  const shade = new T.MeshBasicMaterial({
    map: new T.CanvasTexture(canvas), transparent: true, depthWrite: false, opacity: .63,
  });
  return (size, x, z, angle) => {
    const shadow = k.mesh(scene, shade, new T.PlaneGeometry(size.x*1.45, size.z*1.51), [x,.001,z]);
    shadow.rotation.order = "YXZ";
    shadow.rotation.set(-Math.PI/2,angle,0);
  };
}
