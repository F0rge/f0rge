import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";

// Local metres. +Y is up, +Z is the front. Share geometry and materials
// within one visit so repeated cushions, hardware and chairs stay inexpensive.
export function kit(material) {
  const cache = new Map();
  function shape(key, create) {
    if (!cache.has(key)) cache.set(key, create());
    return cache.get(key);
  }

  function group(parent) {
    const node = new T.Group();
    parent?.add(node);
    return node;
  }

  function mesh(parent, paint, geometry, at = [0, 0, 0]) {
    const node = new T.Mesh(geometry, paint);
    node.position.set(...at);
    node.castShadow = !paint.transparent;
    node.receiveShadow = true;
    parent.add(node);
    return node;
  }

  function block(soft) {
    return (parent, paint, size, at, radius = soft ? .075 : 0) => {
      const r = Math.min(radius, Math.min(...size) * .49);
      const geometry = shape(`box-${size}-${r}-${soft}`, () => {
        if (!r) return new T.BoxGeometry(...size);
        const box = new RoundedBoxGeometry(...size, soft ? 6 : 3, r);
        if (!soft) return box;
        // A little crown on each upholstered face, tapering to zero at seams.
        const { position } = box.attributes;
        const crown = Math.min(.022, Math.min(...size) * .085);
        for (let i = 0; i < position.count; i++) {
          const xyz = [position.getX(i), position.getY(i), position.getZ(i)];
          const falloff = xyz.map((v, j) => 1 - (2 * v / size[j]) ** 2);
          const bulge = xyz.map((v, j) => v + crown * (2 * v / size[j]) * falloff[(j+1)%3] * falloff[(j+2)%3]);
          position.setXYZ(i, ...bulge);
        }
        return box;
      });
      return mesh(parent, paint, geometry, at);
    };
  }

  function cylinder(parent, paint, top, bottom, height, at, sides = 48) {
    const geo = shape(`post-${top}-${bottom}-${height}-${sides}`,
      () => new T.CylinderGeometry(top, bottom, height, sides));
    return mesh(parent, paint, geo, at);
  }

  function rod(parent, paint, a, b, radius, sides = 12) {
    const direction = new T.Vector3(...b).sub(new T.Vector3(...a));
    const centre = a.map((v, i) => (v + b[i]) / 2);
    const post = cylinder(parent, paint, radius, radius, direction.length(), centre, sides);
    post.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), direction.normalize());
    return post;
  }

  function pipe(parent, paint, points, radius, closed = false) {
    const curve = new T.CatmullRomCurve3(points.map((p) => new T.Vector3(...p)), closed);
    return mesh(parent, paint, new T.TubeGeometry(curve, Math.max(20, points.length * 4), radius, 8, closed));
  }

  function ball(parent, paint, size, at) {
    const node = mesh(parent, paint, shape("ball", () => new T.SphereGeometry(.5, 32, 24)), at);
    node.scale.set(...size);
    return node;
  }

  return { group, mesh, mat: material, box: block(false), pillow: block(true), ball, cylinder, rod, pipe };
}
