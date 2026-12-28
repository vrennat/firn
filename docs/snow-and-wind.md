# How snow moves in wind

**Start with the wind at the branch.** A sheltered fir can pass the same
gust test as an exposed one, then drop its snow into almost still air. That
disagreement is worth testing before spending more on particles. Switching
the trigger outright could make a forest look too quiet.

This note follows a separate Gemini search on snow and wind. I checked
seven videos against the field literature and traced Firn's wind, branch and
spray code. The experiment below changes no game settings.

## Where to look

Times here are on the source clock. In the local motion viewer, **Key moment**
accounts for any trim. Slow-motion and edited clips establish the sequence
and shape of the movement. They cannot establish real speeds without a time
base and a length scale.

| Reference | What moves | What stays put |
| --- | --- | --- |
| [Field saltation footage](https://tc.copernicus.org/articles/10/3043/2016/) · [supplement](https://tc.copernicus.org/articles/10/3043/2016/tc-10-3043-2016-supplement.zip), `Mar3--16.mp4` 20–31 s | Large pieces roll or tumble among short, separate hops by smaller grains. | The surface line gives a reference for height. Its angle in the picture includes the camera tilt. |
| [Low drifting snow, Kõrvemaa](https://commons.wikimedia.org/wiki/File:Video_of_low_drifting_snow_in_K%C3%B5rvemaa,_Estonia_in_January_2022.webm) · 10–21 s | Bright strands skim a bank. Wisps peel away into shadow. | Adjacent patches stay almost still. |
| [NPS, Lamar Valley](https://www.nps.gov/media/video/view.htm?id=48A14C8B-155D-451F-67B2FBA768C5226F) · 4–17 s | A backlit veil lifts, stretches and loses contrast downwind. | New strands keep starting at the same lip. |
| [Snowfall at 240 fps](https://commons.wikimedia.org/wiki/File:Snowfall-240fps.webm) · 1–2.25 s, slowed eightfold in the viewer | Against dark needles, flakes drift down together but pass one another at different angles. | The background reveals how much of the motion is shared. |
| [NPS, Blacktail Plateau](https://www.nps.gov/media/video/view.htm?id=48125E0C-155D-451F-67CA58721CBA73C6) · 1–9 s | Fresh flakes pass in front of the branch. | The cap retains a lumpy outline. This clip shows a loaded branch before any release. |
| [Wind in Pemaquid](https://commons.wikimedia.org/wiki/File:Izzy_sustained_winds_pemaquid.webm) · 0–3.6 s | Snow obscures gaps between the lower trunks in patches. | Tree spacing makes the depth of the patch visible. |
| [Blowing snow in Milton](https://commons.wikimedia.org/wiki/File:Blowing_Snow_in_Milton,_Florida.webm) · 10–17.7 s | A diffuse cloud briefly hides distant trees. | A building edge remains legible in the foreground. |

## A controlled wind comparison

[Firn's air model](../crates/firn-sim/src/air.rs) advects four waves
with wavelengths of 210, 97, 43 and 19 m. `Air::at` gives the unsheltered
gust. `Air::over` applies [terrain and tree cover](../crates/firn-world/src/lib.rs)
near the snow and fades their influence from 4 to 20 m above it.

[Branch snow](../crates/firn-app/src/branches/snow.rs) tracks three height
bands in four sectors. Its weather check uses `at` at the trunk, while a
released clump uses `over` at its branch. I isolated the wind test by sampling
the same horizontal position, asking how often speed was above 12 m/s and
rising over the previous quarter second.

| Assumed local exposure | 2 m above snow | 14 m | 20 m |
| --- | ---: | ---: | ---: |
| Sheltered, 0.70 | 4.68 ± 0.35% | 18.95 ± 0.48% | 26.66 ± 0.64% |
| Open, 1.00 | 26.66 ± 0.64% | 26.66 ± 0.64% | 26.66 ± 0.64% |
| Exposed, 1.35 | 46.76 ± 0.42% | 34.90 ± 0.60% | 26.66 ± 0.64% |

Each cell has 32 paired seeds, 1 through 32, with 2,400 samples per seed
over ten simulated minutes. Values are mean percentages ± population standard
deviation across seeds, in percentage points. The samples within a gust are
correlated. I chose a 12 m/s mean along +Z, gust strength 0.55, change 0.5
and a flat test surface. The current open-air test passed 20,474 of 76,800
checks. At 2 m, the sheltered version passed 3,592 of them. These counts
precede random selection, sun, available load and the actual shake.

## What shows up on screen

I recorded the following pairs in Firn at 60 Hz. In each pair the viewer
can switch clips at the same instant. These are single runs. The spreads
below measure variation across consecutive frames within a run.

**Two surfaces.** I used the same powder skis, steering input and initial
speed of 13 m/s on the [test hill](../crates/firn-sim/src/test_hill.rs).
Both clips cover 265 frames. I measured the mass of the simulated snow
parcels still in flight at each frame.

| Lane | Mean ± population SD | First edge change | Final speed |
| --- | ---: | ---: | ---: |
| Groomed | 5.0 ± 2.4 g | 1.77 s | 17.4 m/s |
| 40 cm of powder | 2.46 ± 0.62 kg | 1.82 s | 12.8 m/s |

In Firn the thicker plume mostly stays below the knees. Compare the
[Hintertux footage](https://commons.wikimedia.org/wiki/File:Hintertux_Tiefschneefahren_in_der_Laermstange.02.ogv)
where the cloud can obscure the lower body. Turn shape, speed, snow depth
and camera angle all affect the apparent height. Track where the cloud
lingers after the edge change before tuning its mass.

**A rising gust.** At the skier, wind speed rose from 8.2 to 15.5 m/s
in 1.75 s. Across 180 frames the mean was 12.4 m/s with a population
standard deviation of 2.5 m/s. The two runs have identical logged
motion and wind samples. The headlamp gives the nearest flakes a dark
background. In daylight they are easier to see over the distant trees.
Lighting alone can make a steady particle count look very different.

## Modeling choices to test

1. **Branch loading.** Sample the same sheltered flow at the branch for both
   ends of the quarter-second interval. Compare equally loaded trees in the
   open and behind a windbreak. Keep skier contact immediate and let the
   existing delayed cascade follow. [Hedstrom and Pomeroy](https://research-groups.usask.ca/hydrology/documents/pubs/papers/hedstrom_pomeroy_1998.pdf)
   describe finite interception capacity. [Conifer unloading observations](https://harvest.usask.ca/items/bd7a1efa-12ad-4f8f-a7ed-839f8fd068c2/full)
   associate unloading with gusts and melt, with substantial uncertainty
   about timing. A perfectly repeatable wind threshold alone would overstate it.

2. **Hopping and drifting.** In the [drift shader](../crates/firn-app/src/particles.wgsl)
   keep the emitting patch fixed to the terrain. Let ribbons downstream
   merge and divide, as in [these field observations, figures 6 and 10](https://tc.copernicus.org/articles/18/4775/2024/).
   Close to the camera, distinguish grains lifted by wind from grains kicked
   out by impacts. A grain may rebound or settle. Limit the secondary hops
   to a fixed budget and seed them by patch and time.
   [Snow saltation models](https://tc.copernicus.org/articles/18/1287/2024/tc-18-1287-2024.html)
   explain why launch and impact need separate treatment.

3. **Ski spray.** Keep the mass in [snow parcels](../crates/firn-sim/src/snow/spray.rs).
   Firn already relaxes a parcel's velocity towards the wind by multiplying
   their difference by `exp(−dt/τ)`, then applies gravity. Its density rule
   gives a 0.30 s response time at 100 kg/m³ and 0.84 s at 400 kg/m³. Use
   a fast response for visible fines and a slower one for chunks. Check
   that the fan starts at the loaded edge and the old wake survives the
   turn. Only the parcels deposit mass. Compare [slalom and deep powder](ski-motion.md).

4. **Shelter and depth.** Use one moving wind field for the flakes, the
   short ground streaks and the suspended cloud. Fade distant contrast as
   the cloud travels through the view. For small eddies, [curl noise](https://www.cs.ubc.ca/~rbridson/docs/bridson-siggraph2007-curlnoise.pdf)
   can shape the potential near solids before taking its curl. Test for
   leaks after sampling on the terrain. For lasting deposits, keep
   [preferential loading on lee slopes](https://tc.copernicus.org/articles/4/545/2010/)
   in the [weather history](../crates/firn-sim/src/weather/wind.rs).
   A [material point simulation](https://disneyanimation.com/publications/a-material-point-method-for-snow-simulation/)
   would be useful offline to study compression and clump breakup.

For a comparison, lock the camera, replay input and wind seed. Check the
same gust at the lip, in a tree gap and behind the trees at 30, 60 and
120 Hz. Count releases per loaded tree and measure the delay from contact
to the first falling clump. Verify that changing the view cannot start a
gust, that spray stops at solid terrain and that landed mass balances
across the run. Compare render time on the same hardware before choosing
a particle budget.
