// The files are same-origin assets, fetched only while a room is open. Retain
// decoded image elements as texture sources for WebGL's usual bottom-up upload.
export async function image(name, signal) {
  signal.throwIfAborted();
  const img = new Image();
  const cancel = () => img.removeAttribute("src");
  signal.addEventListener("abort", cancel, { once: true });
  try {
    img.src = "/room/" + name + ".webp";
    await img.decode();
    return img;
  } finally {
    signal.removeEventListener("abort", cancel);
    signal.throwIfAborted();
  }
}

export async function pixels(name, signal) {
  const img = await image(name, signal);
  const { naturalWidth: width, naturalHeight: height } = img;
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  ctx.drawImage(img, 0, 0);
  return { bytes: ctx.getImageData(0, 0, width, height).data, width, height };
}

// Lossless single-channel WebP, in vertex order for each furniture material.
// Rows are padded to 512 pixels except on the rug, which is an ordinary UV map.
export async function visibility(signal) {
  const lengths = {
    "delphine-sofa": 132295,
    "delphine-walnut": 18000,
    "biles-chair": 23496,
    rug: 672 * 564,
  };
  const atlas = { width: 672, height: 564 };
  await Promise.all(
    Object.entries(lengths).map(async ([name, length]) => {
      const { bytes, width, height } = await pixels("visibility-" + name, signal);
      if (width !== (name === "rug" ? atlas.width : 512) || height !== Math.ceil(length / width)) {
        throw Error("Incorrect room shading asset dimensions");
      }
      const values = new Uint8Array(length);
      for (let i = 0; i < length; i++) values[i] = bytes[4 * i];
      atlas[name] = values;
    }),
  );
  return atlas;
}
