# Directing the standard cut

Think of the light passing along a newly unveiled car. A line gives away the contour, a moving reflection describes a radius, then the next cut changes the scale. Each new view answers a question about the previous one. Shape the dark areas as carefully as the lit ones. Resist filling the frame with anonymous black or a material so close that its source is lost.

## Shot map

Frames here are zero-based. The bundled rig keys them at Blender frames 1–174.

| Frames | Intent | What to see |
| --- | --- | --- |
| 0–27 | Outline | Start barely lit. Trace a recognisable edge with a thin strip. |
| 28–55 | Detail | Travel across the first distinctive finish. Keep texture in focus. |
| 56–76 | Material | Reverse angle or scale. Show how a highlight bends over the surface. |
| 77–100 | Angle | Reveal a defining junction with a contrasting direction of light. |
| 101–116 | Surface | A short, close tactile surprise. Preserve a clear point of focus. |
| 117–136 | Curve | Follow the transition between two parts or finishes. |
| 137–148 | Structure | A quick glint on an edge, foot, seam or opening. |
| 149–169 | Profile | Ease wider to connect the details. Drop the light from about 164. |
| 170–173 | Loop | Near-black, with the music already resolving. |

Hamilton used a fine marble edge, brushed gold supports and the underside junction. Parks contrasted the dark faceted arch with pores in pale stone. Maya traced a curved seam through the woven back to the cast shoulder. Transfer the rhythm to new features. Avoid copying another piece's motifs.

## Build the set

- Use local source models when faithful. Otherwise reconstruct a coherent model in metres from the photos. Sculpt the cross-sections, roll the edges, recess stitches and check contact shadows. Compare a neutral-light silhouette and close-up against more than one view. Do not invent visible construction behind missing views.
- A nearly black stage with negative fill and a barely visible cool background preserves separation. Sweep a long narrow softbox across the surface. Add a broad low reflection and an opposing rim sparingly. Shape the highlight by changing strip width, direction, spread and position before increasing exposure. A highlight needs a gradient and room to travel.
- Use object-space or well-unwrapped texture coordinates. Align directional grain with manufacture. Blend broad variation with finer roughness and normal detail. Retain the photographed colour and characteristic pattern. Isolate real texture from the product photo so a room, shadow or highlight is never baked into the surface.
- For stone, keep veins crisp without doubling or mirroring landmarks. For satin metal, vary the brushing subtly along the forming direction and keep highlights narrow enough to see it. For upholstery, match the observed weave or leather grain, vary tension near seams and avoid plastic piping or repeated dark specks. Describe approximations honestly.
- Start around 50–95 mm on a 36 mm sensor. Use a short physical move and small roll. Focus on the visible surface, especially at grazing angles. Try f/11–19 and up to f/25 for close work. Inspect rolling texture at 100%. The approved shutter was roughly 0.024–0.083 of a frame, nearly zero at cuts. Keep the hero readable through the centre crop on a phone.

## Use the helpers

Set SKILL to this skill's absolute folder. Work in a fresh directory per product and revision. Use Blender with Cycles, Python 3 with NumPy for sound, FFmpeg with libx264, ffprobe and a C++17 compiler. The original renders used Blender 5.2 on Metal. Check an empty test frame for a near-black background. On node-based worlds set the Background shader colour directly, as the rig does. Use CPU or another configured Cycles backend when appropriate.

Write a product-specific shoot.py in the working directory. Supply the actual geometry and eight distinct moves. Import the rig before creating the product. It clears the current scene, so run in a fresh background process. The rig sets the camera, near-black world, four rectangular softboxes, motion, fade and output. A shot callback receives its zero-based index and eased fraction. The following example illustrates one move.

```python
import os, sys
sys.path.insert(0, os.path.join(os.environ["SKILL"], "scripts"))
import studio as s

# Build or append the verified piece here, centred in metres with Z up.
def direct(k, t):
    # Example for one front seam. Write the remaining seven to fit the piece.
    if k == 0:
        q = (0.18*t, -0.42, 0.43)
        s.aim((0.26-0.18*t, -1.02, 0.58), q, q, 72, 16, -5)
        s.strip(0, (-0.55+1.1*t, -0.76, 0.72), q, 3.2, s.iv, 0.045, 0.55, 55)
        s.strip(1, (0.62, 0.4, 0.76), q, 5, s.opal, 0.09, 0.62)
    else:
        raise ValueError("Author each remaining shot")

s.shoot(direct)
```

Use aim(camera, look, focus, lens_mm, f_stop, roll_degrees) and strip(index, position, target, watts, linear_rgb, width, height, spread_degrees, tilt_degrees). Lights reset at each frame. Keep the model still or explicitly key its own motion. The rig applies the first and last light envelopes. Choose the shots by viewing proofs, then render the locked revision.

```sh
export SKILL
blender -b --factory-startup --python-exit-code 1 -P shoot.py -- proofs --proof
blender -b --factory-startup --python-exit-code 1 -P shoot.py -- frames
python3 "$SKILL/scripts/score.py" score.wav --voice soft --key 40 --seed 109
python3 "$SKILL/scripts/finish.py" frames score.wav finished
```

Inspect the eight full-resolution proof PNGs. For specific frames use a fresh directory with `--frames 12 38 88`. Increase `--samples` for shimmer, unresolved dark noise or complex reflections. The final pass writes a packed scene and 000.png through 173.png. Allow around 4 GB of temporary space per uncompressed sequence. Keep source and finished output separate.

Pick a sound voice of soft, bright or deep. Change key and seed for each product. The restrained stereo score uses air, subtle material transients and a resolving bass pulse timed to cuts. Audition with sound on and check silent viewing too. An existing approved 7.25-second soundtrack can replace the WAV. Align any alternative composition to the actual edit. If changing duration, adapt the cut map, score, fade, frame checks and Ribbon transitions together.

## Review and handoff

The finisher grades 16-bit RGB, preserves highlights, applies a restrained vignette and dither, and writes a fast-start H.264 BT.709 MP4 with stereo AAC. Run `python3 "$SKILL/scripts/finish.py" --check path/to/film.mp4` on any standard-cut delivery. Verify source resolution separately. A transcoded file cannot prove native detail.

Review the sheet and the decoded movie at normal speed. Compare 1:1 crops at highlight peaks, both sides of each cut and the loop. Look for misplaced focus, texture swimming, denoiser smearing, marching edges, banding, stale proof frames, flashes, clicks or silence. Render corrections into a fresh revision. Select the most descriptive bright moment in each shot for the stills. Use the same finishing quality for the actual browser file. If making a lighter encode, compare it with the master before accepting it.
