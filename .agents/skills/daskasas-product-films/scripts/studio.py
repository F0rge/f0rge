"""Blender background rig for the standard eight-shot product teaser."""

from __future__ import annotations

import argparse
import sys
from math import radians
from pathlib import Path

import bpy
from mathutils import Euler, Vector as V

from film_timeline import BLACK, COUNT, FPS, PROOFS, STARTS

cuts = (*STARTS, BLACK, COUNT)
labels = (
    "Outline",
    "Detail",
    "Material",
    "Angle",
    "Surface",
    "Curve",
    "Structure",
    "Profile",
    "Black",
)
iv, opal, white = (1, 0.876, 0.704), (0.756, 0.861, 1), (0.925, 0.961, 1)
sun, ice = (1, 0.674, 0.334), (0.533, 0.693, 1)

if not bpy.app.background:
    raise RuntimeError("Run in a separate Blender background process")
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.world = bpy.data.worlds.new("Night stage")
# In Blender 5 the active Background node overrides World.color.
night = (0.00023, 0.00027, 0.00031)
sc.world.color = night
if sc.world.node_tree:
    background = sc.world.node_tree.nodes.get("Background")
    if background:
        background.inputs["Color"].default_value = (*night, 1)
sc.render.engine = "CYCLES"
sc.render.resolution_x, sc.render.resolution_y = 2560, 1440
sc.render.resolution_percentage = 100
sc.frame_start, sc.frame_end, sc.render.fps = 1, COUNT, FPS
sc.render.image_settings.file_format = "PNG"
sc.render.image_settings.color_mode = "RGB"
sc.render.image_settings.color_depth = "16"
sc.render.image_settings.compression = 1
sc.render.use_persistent_data = True
sc.render.use_motion_blur = True
sc.view_settings.view_transform = "AgX"
sc.view_settings.look = "AgX - Medium High Contrast"
sc.view_settings.exposure = -0.15
sc.cycles.max_bounces = 2
sc.cycles.sample_clamp_indirect = 1.8
sc.cycles.use_denoising = True
sc.cycles.denoiser = "OPENIMAGEDENOISE"
sc.cycles.denoising_prefilter = "FAST"
sc.cycles.use_adaptive_sampling = True
sc.cycles.adaptive_min_samples = 4
sc.cycles.adaptive_threshold = 0.074
sc.cycles.use_animated_seed = False
sc.cycles.filter_width = 1.10


def add(data):
    obj = bpy.data.objects.new(data.name, data)
    sc.collection.objects.link(obj)
    obj.rotation_mode = "QUATERNION"
    return obj


cam = sc.camera = add(bpy.data.cameras.new("Prime"))
cam.data.sensor_width = 36
cam.data.clip_start = 0.01
cam.data.dof.use_dof = True
cam.data.dof.aperture_blades = 11
lights = [
    add(bpy.data.lights.new(name, "AREA"))
    for name in ("Knife", "Reflection", "Strip", "Bounce")
]
for light in lights:
    light.data.shape = "RECTANGLE"


def rotation(direction, roll):
    return (
        direction.to_track_quat("-Z", "Y")
        @ Euler((0, 0, radians(roll))).to_quaternion()
    )


def aim(camera, look, focus, lens_mm=73, f_stop=16, roll_degrees=0):
    cam.location = camera
    direction = V(look) - V(camera)
    cam.rotation_quaternion = rotation(direction, roll_degrees)
    distance = (V(focus) - V(camera)).dot(direction.normalized())
    if distance <= cam.data.clip_start:
        raise ValueError("Focus is behind the near plane")
    cam.data.dof.focus_distance = distance
    cam.data.lens = lens_mm
    cam.data.dof.aperture_fstop = f_stop


def strip(
    index,
    position,
    target,
    watts,
    linear_rgb,
    width,
    height,
    spread_degrees=170,
    tilt_degrees=0,
):
    light = lights[index]
    light.location = position
    light.rotation_quaternion = rotation(V(target) - V(position), tilt_degrees)
    data = light.data
    data.energy, data.color = watts, linear_rgb
    data.size, data.size_y = width, height
    data.spread = radians(spread_degrees)


def smooth(t):
    x = min(1.0, max(0.0, t))
    return x * x * (3 - 2 * x)


def keys(obj, fields, frame):
    for field in fields.split():
        obj.keyframe_insert(data_path=field, frame=frame)


def animate(direct, shutter):
    for k, label in enumerate(labels):
        start, stop = cuts[k : k + 2]
        sc.timeline_markers.new(label, frame=start + 1)
        for i in range(start, stop):
            u = (i - start) / (stop - start - 1)
            for light in lights:
                light.data.energy = 0
            if k < 8:
                direct(k, 0.58 * u + 0.42 * smooth(u))
                if not any(o.data.energy for o in lights):
                    raise ValueError(f"No light in shot {k} at {i}")
            fade = 0.075 + 0.925 * smooth((u + 0.06) / 0.582) if k == 0 else 1
            if k == 7:
                fade = 1 - smooth((u - 0.69) / 0.31)
            keys(cam, "location rotation_quaternion", i + 1)
            keys(cam.data, "lens", i + 1)
            keys(cam.data.dof, "focus_distance aperture_fstop", i + 1)
            for light in lights:
                light.data.energy *= fade
                keys(light, "location rotation_quaternion", i + 1)
                keys(light.data, "energy size size_y spread color", i + 1)
            sc.render.motion_blur_shutter = 0.001 if i in (start, stop - 1) else shutter
            keys(sc.render, "motion_blur_shutter", i + 1)


def device(backend):
    sc.cycles.device = "CPU"
    if backend == "CPU":
        return
    pref = bpy.context.preferences.addons["cycles"].preferences
    try:
        pref.compute_device_type = backend
        pref.refresh_devices()
    except (TypeError, RuntimeError) as error:
        print("Using CPU", error)
        return
    if any(d.type == backend for d in pref.devices):
        for d in pref.devices:
            d.use = d.type == backend
        sc.cycles.device = "GPU"
        sc.cycles.denoising_use_gpu = True
    print("Cycles device", sc.cycles.device)


def shoot(direct, shutter=0.04):
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument(
        "--device", default="METAL" if sys.platform == "darwin" else "CPU"
    )
    select = parser.add_mutually_exclusive_group()
    select.add_argument("--proof", action="store_true")
    select.add_argument("--frames", nargs="+", type=int)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1 :])
    frames = PROOFS if args.proof else args.frames or range(COUNT)
    if args.samples < 1 or any(i < 0 or i >= COUNT for i in frames):
        parser.error("Use positive samples and frame indices 0 through 173")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    device(args.device)
    sc.cycles.samples = args.samples
    animate(direct, shutter)
    sc.frame_set(39)
    sc.render.filepath = "//renders/"
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(out / "source.blend"), compress=True)
    for i in frames:
        sc.frame_set(i + 1)
        sc.render.filepath = str(out / f"{i:03}.png")
        bpy.ops.render.render(write_still=True)
        print(f"Frame {i} complete", flush=True)
