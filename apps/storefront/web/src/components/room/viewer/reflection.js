import * as T from "three";
import { Reflector } from "three/addons/objects/Reflector.js";
import { placement } from "./interior.js";

// Reflect the actual window, sofa and still life. Schlick's approximation for
// two glass/air interfaces keeps the lower metal rails visible from above.
export function reflectGlass(renderer, scene, m, environment, fine) {
  if (!renderer.extensions.has("EXT_color_buffer_float")) {
    m.glass.opacity = 0.17;
    return () => {};
  }
  const glass = new Reflector(new T.PlaneGeometry(1.196, 0.596), {
    textureWidth: fine ? 800 : 640,
    textureHeight: fine ? 640 : 512,
    multisample: 0,
    clipBias: 0.00008,
    shader: {
      name: "Kinita glass",
      uniforms: { ...Reflector.ReflectorShader.uniforms, strength: { value: 1 } },
      vertexShader: `
        uniform mat4 textureMatrix;
        varying vec4 projected;
        varying vec3 eye;
        void main(){
          projected=textureMatrix*vec4(position,1.);
          vec4 world=modelMatrix*vec4(position,1.);
          eye=cameraPosition-world.xyz;
          gl_Position=projectionMatrix*viewMatrix*world;
        }`,
      fragmentShader: `
        uniform sampler2D tDiffuse;
        uniform float strength;
        varying vec4 projected;
        varying vec3 eye;
        void main(){
          vec3 reflected=texture2DProj(tDiffuse,projected).rgb;
          float grazing=pow(1.-clamp(normalize(eye).y,0.,1.),5.);
          float f=.078+.85*grazing;
          gl_FragColor=vec4(reflected,strength*min(.87,f+.048*min(1.0,reflected.g)));
          #include <tonemapping_fragment>
          #include <colorspace_fragment>
        }`,
    },
  });
  const [x, y, z] = placement.kinita;
  glass.rotation.x = -Math.PI / 2;
  glass.position.set(x, y + 0.4001, z);
  glass.material.transparent = true;
  glass.material.depthWrite = false;
  glass.renderOrder = 2;
  scene.add(glass);
  glass.visible = false;
  return function prepare(cam, evening, plan, settled) {
    glass.visible = false;
    const probe = environment(evening);
    for (const material of [m.chrome, m.glass, m.glassEdge]) {
      material.envMap = probe;
      material.envMapIntensity = material === m.chrome ? (evening ? 0.94 : 0.85) : evening ? 1.32 : 1.55;
    }
    m.brushed.envMap = scene.environment;
    m.brushed.envMapIntensity = evening ? 0.38 : 0.94;
    if (fine) {
      glass.visible = !plan && cam.position.y > 0.423;
      return;
    }
    // Use the baked room reflection while moving. The planar mirror
    // renders another full view, so only turn it on for the final frame.
    // From across the room the tabletop occupies a small fraction of
    // the screen. Blend the live reflection in as the camera gets closer.
    const distance = cam.position.distanceTo(glass.position);
    const blend =
      settled && !plan && cam.position.y > 0.423 ? 1 - T.MathUtils.smoothstep(distance, 3.3, 4.8) : 0;
    m.glass.opacity = T.MathUtils.lerp(0.16, 0.055, blend);
    glass.material.uniforms.strength.value = blend;
    glass.visible = blend > 0;
  };
}
