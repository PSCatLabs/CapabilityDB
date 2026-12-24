# demo/lake

A mountain lake at any hour of the day. Needs pscat 0.8.0 or newer and the package `demo/water`, which paints the reflections, the ripples and the light on the water.

![One lake at sunset, sunrise, midday and night](examples/four-hours.png)

```postscript
(lib/artkit.ps) run
(lib/paintkit.ps) run
(lib/demo-water/water.ps) run
(lib/demo-lake/lake.ps) run

0 0 720 400 << /Hour 18.6 /Seed 1 >> lake-scene
```

| Call | What it does |
|---|---|
| `x y w h opts lake-scene` | The whole picture: `/Hour` 0 to 24, `/Seed`, `/Ripple`, `/Haze`, `/Boat`, `/Reeds` |
| `x y w h opts lake-sky` | The sky alone, with sun or moon, clouds and stars: `/Hour`, `/Seed` |
| `hour lake-light` | The colours of that hour as a dict, to match a title or your own shapes |

The hour changes only the light. The same `/Seed` at two hours is the same place. The sun rises near 6 and sets near 19.

Licence: MIT OR Apache-2.0.
