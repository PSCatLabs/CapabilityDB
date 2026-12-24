# demo/water

Water for Paintkit drawings. Needs pscat 0.8.0 or newer; `artkit` and `paintkit` come with it.

![A sailing boat, its reflection, a buoy in rings and a path of sun glints](examples/morning-sail.png)

| Call | What it paints |
|---|---|
| `x y w h { scene } opts wtr-mirror` | A whole scene reflected in rippled water, in all its own colours |
| `x y w h opts wtr-ripples` | Patches of wind on the surface |
| `cx cy r opts wtr-rings` | Rings spreading from a point |
| `x y w h sx opts wtr-glints` | The glitter path under a low sun or moon at `sx` |

The box `x y w h` is the water; its top edge is the waterline. `opts` may be empty (`<< >>`), and an unknown option is an error. The options are listed above each procedure in `water.ps`.

```postscript
(lib/artkit.ps) run
(lib/paintkit.ps) run
(lib/demo-water/water.ps) run

/scene {                               % a sky and a red roof
  0.98 0.86 0.72 setrgbcolor 0 150 400 250 rectfill
  0.75 0.25 0.18 setrgbcolor
  newpath 80 150 moveto 140 220 lineto 200 150 lineto closepath fill
} def

7 srand scene
7 srand 0 0 400 150 { scene } << /Ripple 0.5 /Tint [0.05 0.3 0.4] >> wtr-mirror
0 0 400 150 << >> wtr-ripples
0 0 400 150 300 << /Color [1 0.8 0.5] >> wtr-glints
```

- `wtr-mirror` runs the scene six times by default (`/Levels` + 1), so keep it cheap. The scene must reach above the waterline by about one and a half times the depth of the water.
- A scene that uses `rand` needs the same `srand` before both runs, as above, or the reflection will differ.
- Every effect has a `/Seed`, and leaves the caller's random stream alone.
- It needs `setalpha`, so it is for pscat, not for other PostScript interpreters.

Paintkit's own `pkwet` can pull a reflection down too, and softer, but only for an element that paints in the colour it inherits, or in colours loaded on the brush.

Licence: MIT OR Apache-2.0.
