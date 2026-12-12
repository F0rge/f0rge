# The integrated Ribbon

For an existing DasKasas checkout, inspect the current product detail, variant gallery and film mapping first. Reuse the storefront implementation when present. Scope the film to the exact photographed SKU. Verify each colour separately. Keep every original angle and the original photo indices, analytics, zoom, variant changes, 3D room and purchase actions working.

- Use the existing gallery footprint. Keep the setting photograph in the upper two thirds and a narrow three-panel filmstrip in the bottom third. Maintain the existing product information position. Use a composite thumbnail to return to Ribbon.
- Pick three complementary stills from the actual film, considering the narrow crop. The moving panel occupies about 46% of the width, the others about 27% each. A single inline film travels left, centre, right and back on the loop. For the standard cut switch at frames 56 and 117 with a gentle transition of about 480 ms. Use the playback clock, including on mobile.
- Start muted when visible. No scrub bar, hover seeking, scroll-driven playback or play gate. Keep sound and expand in fixed corners, independent of the moving panel. Allow pause and resume. Pause offscreen and in hidden tabs. Return muted after switching photos. Honour reduced motion and blocked autoplay with a useful still and a manual start.
- Carry time, pause and mute state into full view and back. On portrait phones offer Fit video and Fill screen with a per-shot focal point. Allow a downward swipe, Escape and an explicit close, restoring scroll and focus. Respect safe areas, orientation, named controls and at least 44 px tap targets. A tap across the strip toggles motion without stealing vertical scroll or photo swipes.
- On missing or broken media, keep an ordinary working photo gallery. Keep previews local and avoid shipping comparison controls, dummy copy or stale product data. Use the page's actual product data and a local media path. For a private live-page mockup use a temporary blob URL for heavy video, releasing it on teardown. Keep originals and review-only assets outside public files.

Check a complete loop at desktop, 320 and 390 px portrait and landscape. Observe actual panel bounds and fixed controls. Verify drag without seeking away from the natural loop, sound, pause, expanded continuity, rotation, keyboard exit, photo and variant switching, failure fallback, reduced motion and that the detail column has not moved. Test on a browser-served product page before describing a storefront integration as working. State when using emulation.

## Prepare the storefront files

Keep the native master private. Make one lighter browser copy per finish from the master, then test it against the original. The following is the starting encode used on the first collection. Increase quality by lowering CRF if texture or shadows suffer. Use a fresh output name.

```sh
ffmpeg -v error -xerror -n -i finished/film.mp4 \
  -c:v libx264 -preset slow -crf 21 -profile:v high -pix_fmt yuv420p -g 48 \
  -x264-params 'aq-mode=3:aq-strength=0.76:deblock=-1,-1' \
  -force_key_frames 'expr:eq(n,28)+eq(n,56)+eq(n,77)+eq(n,101)+eq(n,117)+eq(n,137)+eq(n,149)' \
  -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
  -movflags +faststart+write_colr -c:a copy web.mp4
python3 "$SKILL/scripts/finish.py" --check web.mp4
```

Compare decoded 1:1 crops at identical times and check movement on a full loop. When available use FFmpeg's libvmaf against the master to locate the weakest frames for inspection. Check that the asset streams byte ranges. Avoid preloading a second video for full view.

For this storefront use `apps/storefront/web/public/films/<slug>.mp4` and three 1024 × 576 WebP stills named `<slug>-0.webp`, `<slug>-1.webp` and `<slug>-2.webp` in display order. Use the actual stills from the grade. Match the film entry in `src/components/product-films.ts` under that app. Set the verified SKU, name, tint, poster tile and eight horizontal focus percentages. Check the fourth gallery image is still the correct setting photo. If it moved, update the mapping before enabling the film. Add the SKU to the mapping tests and local product fixture. Run the product-film and room browser tests with `STOREFRONT_TEST_PRODUCT_FILMS=true` and `STOREFRONT_TEST_ROOM=true` on both the fixture and test command.
