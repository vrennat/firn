# Reading a skier's recovery

The player asked for a quick recovery with a visible step into the bindings.
**Keep the approach short and give the heel its own instant of contact.**
When the feet, hips, hands and buckle all stop on the same frame, it is
hard to tell which foot took the weight.

## Footage, frame by frame

I checked these clips visually after a Gemini search. Times refer to each
linked video or loop. The camera angles, cuts and playback speeds vary.
Use the order of events to judge the animation. A single view cannot give
a reliable force, jump height or real-time rotation rate.

| Footage and interval | What to follow | Check in Firn |
| --- | --- | --- |
| [Boot and binding](https://commons.wikimedia.org/wiki/File:Fixation_ski.ogv) · 4.25–4.55 s | The front of the boot stays put. At 24 fps the red lever is down through frame 105, moves at 106 and is up by 107, counting from zero. | Hold the toe in the jaw as the sole comes down. Listen for one short catch on closure. The source footage gives us the motion only. |
| [Pivot in place](https://commons.wikimedia.org/wiki/File:Conversion_ski.ogv) · 0.8–2.75 s | The poles and standing leg anchor the first turn. One tail stays low while its tip lifts and sweeps. The other leg follows once the first is down. | Pause between steps. The supporting foot should stay planted while the free boot clears the heel piece. |
| [Jump turn](https://commons.wikimedia.org/wiki/File:Jumpturn205cm.gif) · 0–1.67 s | The pole tip stays close to its mark. The skis pivot under the chest, the knees fold on contact and the fan grows behind the tails. | Track the pole tip against a fixed spot in the snow. Compare the timing of the landing and the spray. |
| [Cork 720](https://commons.wikimedia.org/wiki/File:Cork_720_ski_%28perfect%29.webm) · 1.3–3.5 s | On leaving the lip the knees come up to meet the reach. The arms and legs open before the skier drops out of sight. The view changes around 4.3 s. | Look for the ski and glove moving towards one another. Release the grab early enough to see the feet extend. The lip obscures first contact. |
| [X Games landing](https://giphy.com/gifs/xgames-x-games-realski-x-games-real-ski-i1BPH12GkgRMRsDrKr) · 3.2–4.6 s | The legs lengthen before touchdown. | Check the change from reach to compression with the torso still travelling forward. |
| [Slalom](https://commons.wikimedia.org/wiki/File:Erika_Terai_als_voorloper_bij_de_slalom_wedstrijd,_-8_feb_2013_a.webm) · 5–10 s | The feet change sides under much quieter, widely spaced hands. Spray stays low and thins between turns. | Follow the chest across two gates. The edge change should be clearer at the feet. |
| [Hintertux powder](https://commons.wikimedia.org/wiki/File:Hintertux_Tiefschneefahren_in_der_Laermstange.02.ogv) · 0–14.8 s and [Rossignol in trees](https://giphy.com/gifs/rossignol-skis-turn-for-every-jonahwilliams-B5G14iGmMQbaSkh5Zq) · 0–1.4 s | The cloud covers the shins before the hands. A broken ribbon lingers along the old arc. In the trees the tips cut across the bank before the plume fills the view. | Keep the initial throw close to the loaded ski. Let the fine fraction drift after the skier has changed direction. |
| [Side fall](https://tenor.com/view/ski-fail-fall-crash-snow-gif-17563707) · 1–2.7 s and [double release](https://tenor.com/vi/view/skiing-fail-skiing-tripped-slidding-ouch-gif-17947471) · first 1.5 s | In the slide the hip and shoulder go down, a broad sheet of snow lifts and the tips remain visible. In the forward fall the skis separate and carry on. | Keep the momentum of a released ski. Make the initial spray pulse and the slower slide distinguishable. |

## From fall to first turn

The footage covers individual movements. I found no clear view of a skier
untangling both feet between two trunks. The order below is my animation
interpretation for that situation.

1. During the fall, follow the ends of both skis as well as the boots.
   The shoulder can turn through a gap that a ski across the slope cannot.
   Check the helmet and pack against firm snow during the roll.
2. When a hand takes weight, look at the glove, the handle and the
   basket together. A wrist can clear a trunk while its pole still cuts
   through a knee. The [tree fit](../crates/firn-app/src/character/trunk.rs)
   adjusts the visible pose while the simulation owns the fall and recovery time.
3. Firn skips the trip to collect lost equipment. During the
   [step](../crates/firn-sim/src/crash/rise.rs), watch the first toe settle,
   then the heel turn down and the second foot come across. A ski that stayed
   attached should stay quiet. The [latch sound](../assets/audio/SOURCES.md)
   uses two mechanical transients and a low knock cut from the game's CC0 recordings.
4. Watch another half second after control returns. The first turn exposes
   a sliding boot, a snapping pole or a loose tail that was hidden by spray.

## Tight openings

Watch the downhill shoulder as a ski sweeps past a second tree. The
skier starts the turn with the shoulder, draws in the trailing leg and
keeps sliding along the bark. During the rise the heel and tip can
take turns being closest to the trunk. Switching between them should
not send the hips back the way they came.

The [motion tests](../crates/firn-app/src/character/motion_tests.rs)
replay the openings at 30, 60 and 120 Hz. They check the dressed
skier, including the bottom of the pack, the glove and the pole basket.
The checks sample vertices against trunk cylinders. They can miss a
contact between frames or a branch crossing the skier. Judge the first
impact separately from the rise, when we expect to see a clear path.

## What happens in the park

I recorded three scripted runs at 60 Hz with a side camera. These times
start at the first displayed frame of each clip in the motion viewer.

**Spin and grab.** On the extra large table the skier completes a 720
with a mute grab. The grab ends at 1.52 s. The distance from the pelvis
to the midpoint of the boots grows from 58 cm to 85 cm in the next 18
frames. Touchdown follows at 1.83 s. By 2.00 s the distance has dropped
to 38 cm. The opening before contact is easy to follow in both the
[cork footage](https://commons.wikimedia.org/wiki/File:Cork_720_ski_%28perfect%29.webm)
and the game. The jumps have different axes. Firn rates this landing
as sketchy.

**Backflip fall.** I ran the same input twice on the large table. On
all-mountain skis the skier lands at 1.87 s, falls at 2.00 s and loses
the skis at 2.13 and 2.15 s. The boots keep moving downhill as the skis
slide behind them. With powder skis the landing comes one frame earlier
and the bindings stay closed through the slide. Compare the tips at
2.35 s with the [forward fall](https://tenor.com/vi/view/skiing-fail-skiing-tripped-slidding-ouch-gif-17947471).
Two runs show two outcomes. Release frequency would require a larger
sample across speeds and angles.

## Further demonstrations

I checked these chapter cues against captions. They are viewing leads.
REI covers [support on the hands at 0:46](https://www.youtube.com/watch?v=WQbkZydXsMU&t=46s)
and [toe then heel at 4:13](https://www.youtube.com/watch?v=FZO-mld1VKY&t=253s).
For technique, compare [a stop at 0:23](https://www.youtube.com/watch?v=NIFNFiUR558&t=23s)
with [absorbing moguls at 1:34](https://www.youtube.com/watch?v=QMuTBK9-kYM&t=94s).
For tricks, follow [takeoff at 1:37](https://www.youtube.com/watch?v=LCRGzuKyBnA&t=97s),
[grabs with poles at 0:36](https://www.youtube.com/watch?v=wWgCIEpE0Ug&t=36s)
and [ski angle on a rail at 1:01](https://www.youtube.com/watch?v=vVQ-rOjU-kI&t=61s).
For falls, compare [the roll and slide at 0:44](https://www.youtube.com/watch?v=wS0HCRMbRRA&t=44s)
with the two loops above. For flying snow, see [Snow and wind](snow-and-wind.md).
