import { RectAreaLightUniformsLib } from "three/addons/lights/RectAreaLightUniformsLib.js";
import * as T from "three";

export function lighting(renderer, scene, m) {
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFShadowMap;
  renderer.shadowMap.autoUpdate = false;
  const sky = new T.HemisphereLight(0xfff6e8, 0xc7997a);
  const sun = new T.DirectionalLight(0xffe6c6);
  sun.position.set(8, 4.68, 2.38);
  sun.castShadow = true;
  Object.assign(sun.shadow.camera, { left: -5.65, right: 5.65, bottom: -4.8, top: 4.8, near: 0.1, far: 22 });
  sun.shadow.mapSize.set(2048, 2048);
  sun.shadow.bias = -0.00015;
  sun.shadow.normalBias = 0.004;
  sun.shadow.radius = 6.7;
  RectAreaLightUniformsLib.init();
  const windowLight = new T.RectAreaLight(0xfff9f0, 4, 4.7, 2.78);
  windowLight.position.set(3.76, 1.77, 0.5);
  windowLight.lookAt(0, 1.42, 0.5);
  const softbox = new T.PointLight(0xffe1b4, 4, 8, 2);
  softbox.position.set(-0.27, 3.23, 0.56);
  scene.add(sky, sun, windowLight, softbox);
  renderer.shadowMap.needsUpdate = true;
  // Keep the number of lights constant when a wall moves out of view. Changing
  // intensities avoids compiling new shader variants in the middle of a drag.
  const sconces = [];
  scene.traverse((o) => {
    if (o.userData.sconce) sconces.push([o, o.parent]);
  });
  for (const [lamp] of sconces) scene.attach(lamp);
  let intensity;
  function updateSconces() {
    for (const [lamp, wall] of sconces) {
      lamp.intensity = wall.visible && wall.parent.visible ? intensity : 0;
    }
  }
  function lights(evening) {
    scene.environmentIntensity = evening ? 0.121 : 0.198;
    sky.intensity = evening ? 0.315 : 0.65;
    sky.color.set(evening ? 0xb5c9fb : 0xfff9f4);
    sun.intensity = evening ? 0.11 : 4.68;
    sun.color.set(evening ? 0x9bb7ff : 0xffedcd);
    softbox.intensity = evening ? 10.5 : 1.86;
    windowLight.intensity = evening ? 0.76 : 4.26;
    windowLight.color.set(evening ? 0xa2b9ff : 0xfff8ef);
    intensity = evening ? 1.37 : 0.46;
    updateSconces();
    m.shelf.emissiveIntensity = evening ? 0.41 : 0.12;
    m.sheer.emissiveIntensity = evening ? 0.034 : 0.47;
    m.outside.color.setRGB(...(evening ? [0.032, 0.073, 0.23] : [2.2, 2.1, 1.95]));
    renderer.toneMappingExposure = evening ? 1.04 : 1.02;
  }
  return { lights, updateSconces };
}

// A short-range depth pass brings out small contact shadows in the cushions,
// joinery and panelling. The glass, sheers and floor decals stay out of it.
export function contactPass(renderer, scene, own) {
  const depth = new T.WebGLRenderTarget(1, 1, { depthTexture: new T.DepthTexture(1, 1) });
  const opaque = new T.MeshDepthMaterial();
  const skip = [];
  scene.traverse((o) => {
    if (o.isMesh && o.material.transparent) skip.push(o);
  });
  const occlusion = new T.Scene();
  const screen = new T.OrthographicCamera(-1, 1, 1, -1, 0, 2);
  const mat = new T.ShaderMaterial({
    transparent: true,
    depthTest: false,
    depthWrite: false,
    uniforms: {
      zMap: { value: depth.depthTexture },
      invP: { value: new T.Matrix4() },
      pixel: { value: new T.Vector2() },
    },
    vertexShader: `
      varying vec2 coord;
      void main(){coord=uv; gl_Position=vec4(position.xy,0.,1.);}
    `,
    fragmentShader: `
      uniform sampler2D zMap;
      uniform mat4 invP;
      uniform vec2 pixel;
      varying vec2 coord;
      vec3 pos(vec2 at) {
        vec4 v=invP*vec4(vec3(at,texture2D(zMap,at).x)*2.-1.,1.);
        return v.xyz/v.w;
      }
      vec3 small(vec3 a,vec3 b){return abs(a.z)<abs(b.z)?a:b;}
      void main(){
        vec3 p=pos(coord);
        vec3 dx=small(pos(coord+vec2(pixel.x,0))-p,p-pos(coord-vec2(pixel.x,0)));
        vec3 dy=small(pos(coord+vec2(0,pixel.y))-p,p-pos(coord-vec2(0,pixel.y)));
        vec3 n=normalize(cross(dx,dy));
        float angle=6.283185*fract(52.982*fract(dot(gl_FragCoord.xy,vec2(.06711,.005837))));
        vec2 axis=vec2(sin(angle),cos(angle));
        vec2 radius=min(vec2(.14),vec2(.105)/(-p.z*vec2(invP[0][0],invP[1][1])));
        float occ=0.;
        for(int i=0;i<28;i++){
          float stepSize=(float(i)+1.)/28.;
          vec2 offset=axis*radius*(.066+stepSize*stepSize);
          vec3 d=pos(coord+offset)-p;
          float dist=length(d);
          occ+=max(dot(d,n)/max(dist,.0001)-.087,0.)*(1.-smoothstep(.0,.32,dist));
          axis=mat2(-.73737,.67549,-.67549,-.73737)*axis;
        }
        gl_FragColor=vec4(.029,.013,.008,clamp(occ*.052,0.,.62));
      }`,
  });
  own(depth);
  own(opaque);
  own(mat);
  occlusion.add(new T.Mesh(own(new T.PlaneGeometry(2, 2)), mat));
  return function shade(camera) {
    const { width: w, height: h } = renderer.domElement;
    depth.setSize(w, h);
    mat.uniforms.invP.value.copy(camera.projectionMatrixInverse);
    mat.uniforms.pixel.value.set(1 / w, 1 / h);
    const shown = skip.filter((o) => o.visible);
    shown.forEach((o) => (o.visible = false));
    scene.overrideMaterial = opaque;
    renderer.setRenderTarget(depth);
    renderer.render(scene, camera);
    scene.overrideMaterial = null;
    shown.forEach((o) => (o.visible = true));
    renderer.setRenderTarget(null);
    renderer.autoClear = false;
    renderer.render(occlusion, screen);
    renderer.autoClear = true;
  };
}
