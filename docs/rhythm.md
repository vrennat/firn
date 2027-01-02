# Afterglow

Afterglow is an optional solo mode for native Firn. Choose a track to
build an arcade ridge from its accents and changes of energy. You can also
use the timing and lights on an ordinary run.

## Start a ride

```sh
cargo run --locked -p firn-app --bin firn-app
```

On the title screen, open **Afterglow**. Select a track or **Choose file…**.
The ride starts when the track is ready. **Cancel** stops a load. The
separate music controls on the title screen play background music without
building a ridge.

**Track history** lists your last six tracks on this device. Select one
to ride it again. **Clear history** keeps the music files.

To reuse a local file by its YouTube link, paste a single video link and
choose **Match**. Firn checks your history and local music folder for a
match. If needed, choose **Choose matching file…**. The link identifies
the recording. All audio for this option comes from your files.

On desktop, **Firn Soundtrack 1a** and **Mesabi** by
[Seafarer](https://soundcloud.com/seafarer1) appear as each song becomes
available. [Local soundtrack pairs](../README.md#soundtrack) take priority.
Selecting a track pauses background playback so you can hear the start
of the ride.

For empty slots Firn checks its cache, then requests missing recordings
over HTTPS from `firn-music.vrennat.com`. It verifies each MP3 against its
expected size and SHA-256 before use. Clearing these files causes the next
launch to download them again. The cache lives in the following locations.

- Windows — `%LOCALAPPDATA%\Firn\cache\soundtrack`
- Mac — `~/Library/Caches/local.firn.ski/soundtrack`
- Linux — `$XDG_CACHE_HOME/firn/soundtrack`, normally `~/.cache/firn/soundtrack`

You can also drop a local MP3 or 16-bit PCM WAV on the title screen.
Mac and Windows also accept AAC in an M4A file.
For a direct start, the built application also accepts `--rhythm FILE`.
Use a file drop to keep the path out of command history and process arguments.

Choose mono or stereo audio at 8–48 kHz, up to 30 minutes long. The file
limit is 128 MiB for MP3 and M4A or 336 MiB for WAV.
A silent or unreadable replacement leaves an active
track playing. Use a regular file on disk. If a cloud shortcut or link fails,
copy the downloaded audio into a local folder and drop that copy.

Firn sets one volume adjustment for each track and limits it to leave
room for ski sounds. Your original file stays untouched.

The first 1.5 seconds are a silent run-up. On open snow, a pair of blue
or green flags marks an optional turn. Aim for the stripe between the
flags on the beat, or ski around either side. When two lines of three
appear, pick the left or right line or glide down the middle. Skipping
a gate keeps your points and chain intact.

At a box, follow the blue **Air** arrow to take the side jump, stay
between the lime edges for a grind, or steer to the opposite side for
open snow. The jump can be on either side. Mint marks the landing.

On a controller, strong musical accents give short pulses between turns.
Gates, carves, rail contacts and landings take priority. Adaptive triggers on
supported controllers follow ski pressure and release in the air and in
a fall. Pausing clears the feedback.

| Move | Keyboard | Classic controller |
| --- | --- | --- |
| Slalom or carve | Steer with A or D | Steer with the left stick |
| Slide sideways on a box | Tap A or D as you get on | Push the left stick sideways at entry |
| Pop off a [grind](rails.md) | Hold Space, then release | Flick the right stick from down to up |
| Spin or backflip on a [jump](freestyle.md) | Press A or D to spin, S to flip back | Flick the left stick sideways or back |
| Grab in flight | Press an arrow key | Use the right stick |
| Rejoin at the current musical time | Press R or X | Press the west face button |

For a trick, make a fresh move just before the lip or once airborne.
For a 180 on open snow, crouch and pop, then push the left stick sideways
as the legs extend. A turn held well before the pop stays a turn.
Release when **Open to land** appears to help the rider open up in time to
land. A fall briefly softens the high notes. The track keeps playing at
the same speed, the view fades and you rejoin the ridge a second and a half
later. Gates stay where they are meanwhile. You can still earn one that is
ahead of you when you are back on your skis.

Colours drift over the flags of a gate and keep off the arrow. Blue stays among
blues and violets, green among greens and gold. Light climbs the poles and runs
along the line between them, and a snare sends a pink pulse through both.
Three strands of light join the flags over the run, high enough to see what lies
behind. They swell as the beat comes near, burst apart when the gate is taken in
time, and go grey and sink when it is missed. Reduced motion leaves them out.
When the song has a clear snare, two jagged pink lines run out over the snow on
each hit and the crystals beside the run light up. In passages without one they
stay dark.
**Reduced motion** keeps a steady chase camera and turns off animated
lighting. The flags and the stripe stay visible.
**J** cancels a load or leaves Afterglow. In the last three seconds of a song
waves of light run from your skis down the valley. Then the ridge stops, still
lit, and your results appear. From there, go on to the next song, choose another,
ride the same one on a new ridge, watch the replay or return to the main menu.

The line at the bottom shows how far the song has come and the time left. Your
best score on the song is under the total, and the results say when you beat it.
The song list shows it too.
Only a ride to the end of the song counts. Best scores stay on this computer. A
file of your own is known by its name and length, so you can move it to another
folder.

To ride several songs in a row, press **Y** on a song in the picker or in the
track history. That puts it at the end of your playlist, and pressing again
takes it off. **Y** on **Choose file…** adds files from your computer, and
several files dropped on the window together all go on the playlist. Then
choose **Play playlist** or any other song. Five seconds after a song ends the
next one on the playlist starts by itself. Any press stops the countdown. The playlist
lasts until you close the game.

On an ordinary mountain run the score appears and the run goes on.
Menus, loss of focus and
replay pause the music. Photo mode and replay show your Afterglow ride.
Close them to return to the ridge.

The light on the snow covers the whole run and reaches past the outside gates,
so no line down the hill looks like the only one. It dims around a gate's
stripe and over the bank that rises under a landing.

**Settings → Audio → Music** controls both Afterglow and the soundtrack.
At zero, the ridge keeps time in silence. Master volume affects all audio.

For an ordinary mountain run, start skiing first and then drop the track.
Try the boxes and kickers at **Terrain parks → Freight Yard**. You control
speed, line and takeoff as usual. The arcs move over the existing snow.

## Link moves

Edge toward a gate and cross the stripe on snow with both bindings inside
the opening within 180 ms of the beat. That adds 300 points before the
multiplier and one link. A light turn can earn the gate on its own.
Ski through a flag and it goes down in a burst of light, then swings back up.
That costs nothing and scores nothing.
A successful crossing sends a gold ripple across the snow unless reduced
motion is on.

On an open accent, turn, launch, grind, pop or land within 180 ms. A slide,
rotation or grab held across it also counts. Each accent scores once. Popping
can upgrade a slide on the same beat. A short hop onto a box counts as one
grind. A linked jump longer than 240 ms carries a bonus to touchdown even
between beats. Firn judges a clean trick after contact and adds the extra
points to that landing. Every three consecutive hits raise the multiplier
for the next one, up to six times.

## How the ridge works

Each time you choose a song it gets a new ridge. A random seed picks which
strong beats become jumps, how high they are, which way the valley bends and
where the boxes and rolls lie. Takeoffs and landings stay on the music.
While you are in the air the snow below rises or sinks a little, so you touch
down on a strong beat up to 0.3 s early or 0.2 s late, or else on the nearest
beat. It never rises early under a trick.
**Restart** during a song stands you up again on the same ridge. The session
log holds the seed, so the same version can rebuild a ridge from the song.

The seed also picks the place: the mountain walls, where the moon stands and
how large it is, how the crystals gather, and one of five colour moods. A mood
tints the sky, the walls and, less, the snow. The song's own colours stay on
top, and gates and rails keep theirs. There is no sun over the ridge, so the
light shafts of a day on the mountain are left out.

One background import decodes stereo PCM and measures changes in three
frequency bands. The device playback clock includes the reported output
delay. It drives the scoring window, snow simulation and light cues. A
local tempo estimate fills in the beats between large accents. A short
pulse runs down each ski trail and spreads over the snow. A slower,
centred window anticipates changes in section and shifts the valley and
northern lights from deep blue to emerald.

On tracks with a steady beat, the generator favours big jumps at
section changes. The launch can come early so you hear a breakdown
in midair. Curved boxes fit between jumps. The same valley lies side by side
with itself every 84 m, with every jump and every box, so wherever you ski the
next one is close. Snow is banked up to the boxes. You slide across one
without tripping, and get on from the front or with a jump. You can find gates
on the ridges between the valleys, beside a jump or opposite a side hit. Each
pair stays where it first appears and leaves steering to you.

When you ski straight at a jump, a gate for the time after it can appear just
before the lip. It is a little wider than others, and stands where your speed
will take you about a second or two after you land.

Gates open 11 to 13 m wide. Most show up about 2.4 s before their beat,
and at least 0.6 s lies between two. A beat that comes sooner keeps its
light and gets no gate. Before placing one, the game works out where an
easy turn can take you from your speed, your line and the gates still
ahead, and leaves the beat empty if none gets there. Going straight on
never scores, and no more than three gates in a row open on one side.
Snow, bumps and your own line still vary, so a few gates need more than an
easy turn.

Now and then, at most every half minute, the run splits. A left and a
right gate share a beat and show up a little earlier, after a short pause.
Both stay possible for about a second. Without room for that, a single
gate shows. Head for one, and the rest of that side opens. Go down the
middle to skip both.

Firn's normal solver runs on that snow. Before you drop in, the generator
spaces the jumps, boxes and banks to account for speed lost on each jump
and regained on open snow. Tucking, braking or skiing a different line
changes when you get there. A fresh sideways push at the lip starts
a spin, while a held approach turn can carry through without one.
Each millisecond of simulation checks for contact and trick timing. The
release prompt stays visible for at least a quarter second while the trick
is held in flight. An independent ride keeps its snow, restarts and tricks
separate from the ordinary run. A file dropped during free skiing leaves
that physics alone.

Firn keeps music, paths, timing maps and rhythm scores out of settings,
run files and multiplayer messages. It never uploads your local songs.
All native packages include Afterglow.

## Repeatable tests

```sh
cargo test --locked -p firn-app --lib rhythm::
```

The suite uses diagnostic clicks and silence. The generated course test
drives a continuous 31-second route with the same inputs at both motion
settings. It checks all six test posts, three grinds and two clean tricks.
Other checks cover fast reversals, held tucks, early and late inputs,
tempo changes and rests. The Freight Yard test covers free skiing,
timing offsets and staged approaches.

To render the generated course with clicks, use a fresh local output folder,
a GPU and ffmpeg. Change the folder and set `FIRN_RHYTHM_VIEW=reduced` for
the matching reduced-motion ride.

```sh
FIRN_RHYTHM_OUT="$HOME/firn-descent" FIRN_RHYTHM_MOVIE=1 \
  cargo test --locked -p firn-app --lib \
  rhythm::study::descent::pictures -- --ignored
```

The other ignored checks exercise the GPU pipeline, a muted audio output
with generated WAV and MP3 files, and capture on Freight Yard. For that
capture, set `FIRN_RHYTHM_FLOW=1` to select the continuous route.
