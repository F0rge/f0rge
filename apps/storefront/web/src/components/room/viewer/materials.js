import * as T from "three";

// Independent seeded streams keep the styling identical on every mount.
export function random(seed) {
  return () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
}

export function softShadow(w, h, blur, radius = 0) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 512;
  const c = canvas.getContext("2d");
  c.fillStyle = "#fff";
  c.filter = "blur(" + blur + "px)";
  c.beginPath();
  c.roundRect(256 - w / 2, 256 - h / 2, w, h, radius);
  c.fill();
  const map = new T.CanvasTexture(canvas);
  map.wrapS = map.wrapT = T.RepeatWrapping;
  map.anisotropy = 4;
  map.colorSpace = T.SRGBColorSpace;
  return map;
}
export const surface = (color, roughness = 0.7, metalness = 0, more = {}) =>
  new T.MeshStandardMaterial({ color, roughness, metalness, ...more });

export function finishes(maps) {
  const { linen, floor, woven, wall, back } = maps;
  const leather = {
    map: maps.leatherMap,
    normalMap: maps.leatherNormalMap,
    roughnessMap: maps.leatherRoughnessMap,
  };
  const walnut = { map: maps.walnutMap, normalMap: maps.walnutNormalMap };
  return {
    sofa: new T.MeshPhysicalMaterial({
      color: "#98937f",
      roughness: 0.5,
      ...leather,
      normalScale: new T.Vector2(0.71, 0.71),
      clearcoat: 0.13,
      clearcoatRoughness: 0.44,
    }),
    chair: new T.MeshPhysicalMaterial({
      color: "#6e6962",
      roughness: 0.52,
      ...leather,
      normalScale: new T.Vector2(0.51, 0.51),
      clearcoat: 0.19,
      clearcoatRoughness: 0.42,
    }),
    threadSofa: surface("#827968", 0.79),
    threadChair: surface("#59544f", 0.76),
    brushed: surface("#dedfe0", 0.29, 0.91, {
      map: maps.steelMap,
      normalMap: maps.steelNormalMap,
      envMapIntensity: 1.12,
    }),
    walnut: surface("#f3ece7", 0.413, 0, { ...walnut }),
    darkWood: surface("#938f8c", 0.54, 0, { ...walnut }),
    chrome: surface("#c8d1df", 0.087, 0.977, { envMapIntensity: 1.32 }),
    glass: surface("#e2f6f2", 0.055, 0.14, {
      transparent: true,
      opacity: 0.055,
      depthWrite: false,
      envMapIntensity: 1.3,
    }),
    glassEdge: surface("#28564b", 0.09, 0.24, { transparent: true, opacity: 0.8, envMapIntensity: 1.8 }),
    leg: surface("#211714", 0.38, 0.35),
    brass: surface("#bf8b49", 0.31, 0.76, { envMapIntensity: 1.75 }),
    bronze: surface("#503622", 0.38, 0.66),
    stone: surface("#d6c6af", 0.74),
    ceramic: surface("#ded4c5", 0.51, 0, { map: maps.ceramic }),
    pages: surface("#d3bc9c", 0.88, 0, { map: maps.pages }),
    bindingDark: surface("#ffffff", 0.67, 0, { map: maps.bindingDark }),
    bindingLight: surface("#ffffff", 0.67, 0, { map: maps.bindingLight }),
    ink: surface("#27241e", 0.67),
    rug: surface("#fffcf6", 0.99, 0, { map: woven, bumpMap: woven, bumpScale: 0.003 }),
    floor: surface("#dfd4cc", 0.55, 0, { map: floor, bumpMap: floor, bumpScale: 0.001 }),
    wall: surface("#cfbaa1", 0.9, 0, { map: wall }),
    panel: surface("#cfbda6"),
    trim: surface("#e8d8bf"),
    curtain: surface("#ae967d", 0.94, 0, { map: linen, side: T.DoubleSide }),
    sheer: surface("#fff8e4", 0.93, 0, {
      map: linen,
      side: T.DoubleSide,
      transparent: true,
      opacity: 0.41,
      depthWrite: false,
      emissive: "#ffedc5",
      emissiveIntensity: 0.39,
    }),
    outside: new T.MeshBasicMaterial({ map: maps.outside, color: new T.Color(2.2, 2.1, 1.95) }),
    art: surface("#fffdf8", 0.86, 0, { map: maps.art }),
    glow: new T.MeshBasicMaterial({ color: new T.Color(3, 2, 1.1) }),
    shelf: surface("#6e5038", 0.68, 0, {
      map: back,
      emissive: "#dcb993",
      emissiveMap: back,
      emissiveIntensity: 0.35,
    }),
  };
}
