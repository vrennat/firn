# How the skis meet the snow

From **Mountain map**, open **Run setup → Skis & light**. Try **Ultra-compact**
on a gentle groomer, then **Twin tip** and **Flat tail** on the same powder
run. Pivot to switch and watch the end that now leads the turn.

If you’re earning gear, Twin tip is in the starter kit. Flat tail unlocks at
16 marks and Ultra-compact at 24. Height and build change your appearance.
The simulation uses the same 87 kg with equipment for every new skier.

| Pair | Length | Waist | Sidecut radius | Front / rear rise | What to watch |
| --- | ---: | ---: | ---: | ---: | --- |
| Ultra-compact | 90 cm | 112 mm | 5.3 m | 47 / 47 mm | A quick change of direction at low speed. At higher speeds the short edge can slide across the slope. |
| Twin tip | 178 cm | 94 mm | 17.5 m | 65 / 65 mm | In switch, the long upturn helps the tail climb out of loose snow. |
| Flat tail | 178 cm | 94 mm | 17.5 m | 65 / 10 mm | The base stays low farther behind the boot. Look for the tail cutting deeper on the way out of a pivot. |

I chose a centred mount for all three. The long pair share sidecut, mass,
flex and tip. The tail starts to turn up 64 cm behind the boot on the twin
and 79 cm behind it on the flat tail. The small kick at the end of the flat
tail still lets it slide backwards. Both take the same switch input.

## What the footage shows

Gemini 4 Neon found viewing leads from video metadata. I checked timing
against captions and separately sampled the following loops and stills.
These are examples of movement. They do not measure the difference between
two tails under controlled conditions.

* In the [Snowfeet skiboard loops][loops], the turn sends up a fan after
  the skis sweep across the slope. The fan lingers as the skier moves on.
  The one-leg sequence shows how high the free knee can lift while the
  other ski stays loaded. In the spin the arms start around before the
  platforms come free. With short tips there is room to stagger the feet
  through the pivot.
* [Ski Addiction's switch sequence][switch] shows a head turned over the
  shoulder, one foot leading and both knees flexed. Compare the feet in
  the [180][jump] with the deliberately loaded end of a ski in the
  [switch tail butter][butter]. A raised end alone tells us little about
  where the weight is.
* In the [slash sequence][slash], the dense part of the plume curls up by
  the loaded leg and can hide the boots. Farther behind, the cloud spreads
  out. To judge a buried tail, check the position of the ski against the
  undisturbed surface as well as the spray.

Useful cues from captions include the [65 and 99 cm comparison at 2:31][short],
[tip dive at 5:11][dive], [effective edge at 2:36][sidecut],
[an intentional skid at 8:27][skid], [switch stance at 2:37][stance]
and [pressure in powder at 6:08][powder]. The short-ski comparison is a
brand demonstration with one rider.

## How the model responds

The [540 dimensions][specs] give the 90 cm ski its waist, sidecut radius,
62 cm running length and matching kicks. I chose the flex and damping in
Firn. A short ski has less room to shift pressure ahead of the binding.
The skier limits that lever to keep half a boot inside the widest part of
the ski. When snow builds up under the boot at speed, the ankle flexes
to lift the leading end. The correction fades on hard snow and in a
sideways slide.

Track width, slip, drag and spray come from loaded sections of each ski.
[Slalom measurements][slalom] distinguish skidding and carving at different
points on the same ski. [Groomed snow tests][snow] link penetration force
to displaced volume and initial shear resistance to contact area. Neither
study establishes a powder calibration for these skis.

## Comparing the same inputs

These runs use the manoeuvres in the
[equipment tests](../crates/firn-sim/tests/all/equipment.rs). Each simulation
starts on fresh snow at the listed speed and lasts 2.3 seconds. The table
averages the left and right inputs for each pair.

| Test | Ultra-compact | Twin tip | Flat tail |
| --- | ---: | ---: | ---: |
| Change of heading on a 5° groomer at 6 m/s | 42.9° | 27.5° | 28.0° |
| Lateral slip on the same run at 10 m/s | 0.91 m/s | 0.11 m/s | 0.12 m/s |
| Height of the leading tail in switch on 18° cold powder at 12 m/s | −14.1 cm | +2.7 cm | −8.6 cm |

For the turn, steer at 80% for the last second. For switch, pivot half
a second in and steer at 20% for 0.1 seconds. Average slip and height over
both feet for the final half second. Negative heights put the end of the
ski below the undisturbed surface.

The short pair's tighter turn disappears by 10 m/s, as its edges start
to slip. On the powder slope the twin tails rode 10.3 cm higher than the
flat tails on average at 8, 12, 16 and 20 m/s (population standard deviation
0.9 cm across the four means). Even the twins ran below the surface at 8 m/s.

## Keeping pairs distinct

Append a preset to both `SkiPreset` and `SkiPreset::ALL`. Existing tapes
and multiplayer messages use the original ordering. The track format
reserves four bits for a ski, enough for 16 IDs. Check the picker at
small screen sizes before adding more.

All pairs use `SkiShape` for snow samples, collision length, swing inertia
and the released profile. When the skier falls, the loaded ski keeps its
bend and twist, then relaxes over 85 ms. Replaying the inputs from older
builds can lead to a different recovery and route down the mountain.
Snapshots carry the preset through replays and the multiplayer
greeting identifies the remote pair. A length alone can identify a ski
only if it matches a single preset.

[loops]: https://www.snowfeetstore.com/blogs/snowfeet_skiskates_skiboards_snowblades_skiblades_mini_skis_short_skis/skiboarding-snowblading-tutorial-how-to-use-skiboards
[switch]: https://skiaddiction.com/en-eu/blogs/training-education/how-to-ski-switch
[jump]: https://skiaddiction.com/en-eu/blogs/training-education/how-to-180
[butter]: https://skiaddiction.com/blogs/training-education/how-to-switch-tail-butter
[slash]: https://skiaddiction.com/blogs/training-education/how-to-slash
[short]: https://www.youtube.com/watch?v=5Aj5jOPsV3k&t=151s
[dive]: https://www.youtube.com/watch?v=5Aj5jOPsV3k&t=311s
[sidecut]: https://www.youtube.com/watch?v=54dYtsNAk7U&t=156s
[skid]: https://www.youtube.com/watch?v=yZMaPuO8wzA&t=507s
[stance]: https://www.youtube.com/watch?v=VauZQu3er8w&t=157s
[powder]: https://www.youtube.com/watch?v=rrGnSLqGF9o&t=368s
[specs]: https://www.540snow.com/specifications-2025-26/
[slalom]: https://www.frontiersin.org/journals/sports-and-active-living/articles/10.3389/fspor.2020.00025/full
[snow]: https://www.cambridge.org/core/journals/journal-of-glaciology/article/measurement-of-mechanical-properties-of-snow-for-simulation-of-skiing/00DD7880EF30BFB651D61146B3EFC3FA
