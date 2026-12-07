---
name: pic4d
description: Make films of a gamma project's chip with pic4D — the layout extruded in 3-D, light travelling through it (the simulated field of a lightsim run, or pulses drawn along the guides), rendered in Blender, with a moving camera. Use when the person asks to film, animate, render or show the chip in 3-D with light, or for a video or poster frame of a design.
---

# Films of a chip with pic4D

A film is a pic4D scene file (`films/<name>.toml`) plus a `[[film]]` entry in
`gamma.toml`. gamma writes the scene from the layout and the layer stack,
pic4D renders it in Blender (EEVEE), and the person watches the frames
arrive in the Films view. Renders are kept under
`results/films/<name>/<render id>/` (frames, `<name>.mp4`, `run.json`).

## The loop

1. `film_list`: the films, their renders, and whether pic4D, Blender and
   ffmpeg are installed on this machine (`blender`, `ffmpeg`), the styles,
   the camera moves, the remote hosts and the simulations a field can come
   from. If pic4D or Blender is missing here, render on a remote host that
   has them (`film_render` with `host`), or tell the person what to install
   (`pip install "pic4d @ git+https://github.com/su3co/pic4D"` in the
   project's Python environment, Blender 4.2 or later).
2. Choose the light:
   - **Simulated field** (preferred when there is a run): `film_create` with
     `field: <simulation>` (or `<simulation>/<run>`). gamma takes the
     frequency-domain monitor on a plane parallel to the chip (or `monitor`),
     the strongest electric component (or `component`, e.g. `Ey`) and writes
     `build/films/<name>/field.npz`. The film shows Re E e^-iωt: the real
     wave travelling and interfering. Run the simulation first (a preview run
     is enough to film) if it has no run with a plane monitor.
   - **Light drawn along the guides**: `film_create` without `field`; pulses
     leave `source` (a port, default `o1`) and follow the guides. It is an
     illustration computed from the layout alone and pic4D captions it so;
     say so to the person too.
3. `film_render` with `quality: "preview"` first (640x360, 2 s, 16 samples:
   seconds on a GPU) and look at it with `film_view` (`poster`, `first`,
   `latest` or a frame number). Check the framing, that the light enters
   where it should and that the guides are legible.
4. Adjust the scene file and render the preview again. Useful keys (all in
   `films/<name>.toml`; the full list is pic4D's scene file reference):
   - `frame = [xmin, ymin, xmax, ymax]` (µm): film one region of a large chip.
   - `[camera]` `move` (`orbit`, `turntable`, `topdown`, `flyalong`, `push`,
     `still`), `azimuth`, `elevation`, `zoom`, `target_um`.
   - `[light]` `caption`, `cycles`, `percentile` (field brightness),
     `wavelength_nm`, `source`, `pulses`.
   - `[display]` `widen_um`, `z_scale`: pic4D widens sub-pixel wires and
     exaggerates the film thickness for legibility and records by how much.
   - `[[layer]]` `material` (`si`, `sin`, `sio2`, `metal`, `au`, `doped_n`,
     `doped_p`, `heater`, `polymer`, `water`) and `role` (`core`, `solid`,
     `clad`).
   `film_create` with `overwrite: true` writes the scene again from the
   layout (after layout or stack changes); it replaces your edits.
5. `film_render` (final quality: the film's `size`, `seconds`, `fps`, 48
   samples). EEVEE takes about a second a frame at 1440x1080 on a GPU, ten
   or more without one: a 6 s film at 30 fps is 180 frames. State the time
   before a long render; put it on a host with a GPU when this machine has
   none. `style`, `camera`, `size`, `seconds`, `fps`, `samples` override the
   film's settings for one render.
6. `film_status` follows a render (frames done of how many, the end of
   Blender's output); `film_cancel` stops it. When it is done, `film_view`
   the poster frame and tell the person the render id; the Films view plays
   the video (or the frames, without ffmpeg).

## Styles

`dark` (default), `white` (for a page), `black`, `blueprint`, `terminal`.
A film's `style` in `gamma.toml` is its default; `film_render` can override
it per render.

## Units and coordinates

Layout coordinates in µm, z = 0 at the bottom of the core film. Field files
follow pic4D's format (`E` complex `(n, nu, nv)`, `u`, `v` in µm,
`wavelength_nm`, `plane`, `offset_um`); gamma writes them, you need not.

## References

`film:<name>` names a film in replies; the person can click it.
