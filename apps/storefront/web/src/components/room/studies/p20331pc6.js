import * as T from "three";

// Round a finely divided upholstery blank before bending it into the final shape.
function upholstered(k, parent, fabric, size, at, radius, bend) {
  const geo = new T.BoxGeometry(...size, size[0] > 1 ? 48 : 28, 24, 10);
  const p = geo.attributes.position;
  const inner = new T.Vector3(...size).multiplyScalar(.5).addScalar(-radius);
  const lower = inner.clone().negate();
  const v = new T.Vector3(), core = new T.Vector3();
  for (let i = 0; i < p.count; i++) {
    v.fromBufferAttribute(p, i);
    core.copy(v).clamp(lower, inner);
    v.sub(core).setLength(radius).add(core);
    p.setXYZ(i, ...bend(v.x, v.y, v.z));
  }
  geo.computeVertexNormals();
  return k.mesh(parent, fabric, geo, at);
}

// P20331PC6. Dimensions follow the six component records. Extension is estimated.
export function main(k) {
  const root = k.group(), g = k.group(root);
  g.position.set(-1.6725, 0, -1.5075);
  const linen = k.mat("fabric", "#dfdcd6"), seam = k.mat("linen", "#b9b4ac");
  const dark = k.mat("matte", "#221f20"), nickel = k.mat("chrome", "#b7afa4");
  const foot = (part, x, z) => k.cylinder(part, dark, .034, .032, .046, [x, .023, z], 20);
  // A shallow central pull in the front panel of each back and foot cushion.
  function panel(part, width, height, depth, at, tilt, miter = false) {
    const mesh = upholstered(k, part, linen, [width, height, depth], at, .048, (x, y, z) => {
      const u = 2*x/width, v = 2*y/height;
      const tuck = .012*Math.exp(-6000*y*y) * (1 - T.MathUtils.smoothstep(Math.abs(u), .56, .71));
      z += z > 0 ? .022*(1-u*u)*(1-v*v) - tuck : 0;
      // The two halves of the corner back meet on the room diagonal.
      if (miter) x += (at[2] + z*Math.cos(tilt) + y*Math.sin(tilt)) * (.5-x/width);
      return [x, y, z];
    });
    mesh.rotation.x = tilt;
    return mesh;
  }

  // The wedge has a clipped nose between the two perpendicular rows.
  const outline = new T.Shape();
  outline.moveTo(.045, .045);
  for (const [x,z] of [[1.33,.045],[1.33,1.036],[1.036,1.33],[.045,1.33]]) outline.lineTo(x,z);
  outline.closePath();
  const base = new T.ExtrudeGeometry(outline, { depth: .355, bevelSize: .043, bevelThickness: .043, bevelSegments: 7 });
  base.rotateX(Math.PI/2);
  k.mesh(g, linen, base, [0,.44,0]);
  for (const [x,z] of [[.08,.08],[1.3,.08],[.08,1.3],[1.29,.98],[.98,1.29]]) foot(g,x,z);
  k.rod(g,seam,[1.284,.25,1.143],[1.143,.25,1.284],.003);

  for (const left of [false, true]) {
    const row = k.group(g);
    if (left) {
      row.rotation.y = Math.PI/2;
      row.scale.x = -1;
    }
    const end = left ? 2.075 : 2.405;
    panel(row, 1.371, .61, .266, [.6875,.347,.134], 0, true);
    panel(row, 1.371, .325, .242, [.6875,.558,.293], -.29, true);
    panel(row, 1.371, .118, .346, [.6875,.716,.175], -.025, true);
    for (const x of [1.725, end+.35]) {
      const reclined = x > 2.075;
      const part = k.group(row);
      part.position.x = x;
      for (const a of [-.277,.277]) for (const z of [.08,.95]) foot(part,a,z);
      k.box(part,linen,[.696,.605,.278],[0,.344,.14],.032);
      if (reclined) {
        k.box(part,dark,[.625,.242,.768],[0,.166,.642],.025);
        k.pillow(part,linen,[.697,.19,.812],[0,.39,.687],.079);
        panel(part,.696,.358,.227,[0,.598,.352],-.43);
        panel(part,.694,.251,.158,[0,.853,.23],-.43);
        panel(part,.692,.404,.105,[0,.318,1.21],-.756);
        for (const dx of [-.266,.266]) {
          k.rod(part,dark,[dx,.11,.953],[dx,.31,1.184],.016);
          k.rod(part,dark,[dx,.284,.956],[dx,.148,1.248],.016);
        }
        k.rod(part,seam,[-.3,.344,.001],[.3,.344,.001],.003);
      } else {
        panel(part,.697,.437,.828,[0,.261,.62],0);
        panel(part,.696,.325,.242,[0,.558,.293],-.29);
        k.pillow(part,linen,[.694,.118,.36],[0,.715,.178],.057);
      }
    }
    const arm = end+.82;
    for (const z of [.08,.955]) foot(row,arm,z);
    k.box(row,linen,[.238,.613,1.044],[arm,.35,.525],.042);
    k.box(row,linen,[.236,.035,1.03],[arm,.645,.525],.017);
    k.rod(row,dark,[arm+.12,.34,.284],[arm+.12,.34,.766],.009);
    k.box(row,nickel,[.012,.037,.087],[arm-.119,.561,.763],.005);
    for (const z of [.747,.779]) k.ball(row,dark,[.009,.013,.013],[arm-.126,.561,z]);
  }

  const consoleUnit = k.group(g);
  consoleUnit.position.x = 2.24;
  for (const x of [-.105,.105]) for (const z of [.074,.96]) foot(consoleUnit,x,z);
  k.box(consoleUnit,linen,[.326,.483,1.042],[0,.285,.523],.038);
  k.box(consoleUnit,linen,[.327,.307,.29],[0,.505,.147],.041);
  k.pillow(consoleUnit,linen,[.32,.08,.431],[0,.56,.511],.036);
  for (const x of [-.076,.076]) {
    k.cylinder(consoleUnit,nickel,.054,.05,.009,[x,.529,.915]);
    k.cylinder(consoleUnit,dark,.045,.045,.004,[x,.534,.915]);
  }
  k.cylinder(consoleUnit,nickel,.048,.048,.004,[0,.527,.804]);
  return root;
}

// P62674. The grey woven shell continues around both arms in a single sweep.
export function accent(k) {
  const g = k.group(), fabric = k.mat("fabric","#989590"), cord = k.mat("fabric","#726e69");
  k.cylinder(g,k.mat("matte","#302e2d"),.272,.272,.017,[0,.0085,.103]);
  k.cylinder(g,k.mat("metal","#c2b9ae"),.308,.308,.027,[0,.029,.103],80);
  const profile = [[0,.039],[.299,.039],[.318,.05],[.328,.078],[.337,.319],[.335,.363],
    [.329,.384],[.311,.41],[.271,.434],[.191,.451],[.106,.46],[0,.463]];
  k.mesh(g,fabric,new T.LatheGeometry(profile.map(([r,y]) => new T.Vector2(r,y)),96),[0,0,.103]);
  k.mesh(g,cord,new T.TorusGeometry(.33,.0025,8,96),[0,.384,.103]).rotation.x = Math.PI/2;
  function wrap(x,y,z) {
    const a = T.MathUtils.clamp(x/.383,-Math.PI/2,Math.PI/2);
    const r = .376-z+.007*(1-(y/.277)**2);
    return [r*Math.sin(a), y+.372, -r*Math.cos(a)+Math.abs(x-.383*a)];
  }
  upholstered(k,g,fabric,[1.564,.554,.114],[0,0,0],.046,wrap);
  for (const z of [-.019,.019]) {
    const line = Array.from({length:25},(_,i) => wrap((i-12)*.061,.277,z));
    for (const sign of [-1,1]) {
      const edge = [[.757,.271],[.776,.253],[.782,.226],[.782,0],[.782,-.222]].map(([x,y])=>wrap(sign*x,y,z));
      if (sign < 0) line.unshift(...edge.reverse());
      else line.push(...edge);
    }
    k.pipe(g,cord,line,.0025);
  }
  upholstered(k,g,fabric,[.539,.396,.145],[0,.62,-.177],.048,(x,y,z) => {
    const centre = 1-(x/.27)**2;
    return [x,y*(1-.067*centre),z+.033*(1-centre)+.027*centre*(1-(y/.198)**2)*Math.sign(z)];
  }).rotation.x = -.235;
  return g;
}
