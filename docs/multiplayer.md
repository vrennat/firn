# Multiplayer

Use the same desktop build. Players see each other’s turns and spray
and can ski over shared tracks. Firn connects to other players only when
you choose a multiplayer mode. Separately, the desktop game downloads missing
[soundtrack recordings](../README.md#soundtrack) in the background at launch,
even if the sound is muted.

## Joining the shared mountain

Choose **Ride with others** on the 0.1.1 title screen. You start skiing
at Bell House on Alderhorn as soon as you connect. You can arrive first,
take a lift, or meet someone already on a run. The map marks other skiers
and the arrow points to the closest one. Everyone skis the same powder under a shared sky. A day takes 40 minutes,
with snow showers about every 13 minutes. The snow under your skis stays
the same. Conditions shows the current light and weather. The sky follows
your computer’s clock, so a clock that’s off will see a different hour.
Replays and movies follow the sky you skied under.

You choose your own gear. If you edited snow in the F1 tuning
panel, joining sets those edits aside until you disconnect. Snow editing
and A/B comparison runs are available again when you leave.

There is one public mountain, with space for 16 skiers. If it fills up,
try again after someone leaves. The first skier can leave at any time.
Each connection lasts up to an hour. If yours ends you can finish your
run alone. Return to the title screen and choose **Session → Disconnect**
to restore your solo mountain, starting point and weather. Choose **Ride with others**
again to rejoin.

Anyone on the shared mountain can see your skier, equipment, movements
and new ski tracks. A glancing hit can nudge you sideways. A fast collision
can knock both skiers down. The relay keeps the current group in memory.
A newcomer joins the live run without
downloading earlier tracks. The game sends no name, chat, voice, songs,
replays, video or feedback notes to other skiers. Cloudflare relays the
gameplay over gRPC on port 443. If you play a recorded input run,
sharing pauses until you use **Mountain map → Drop in**. You can start
another input recording after that drop. Your next live run uses your
own skier tuning and the mountain’s shared snow. Wait for the mountain to load before using
the F1 recorder.
For a run with just one friend, use an invitation instead.

On a shared run the map can stay open while other skiers keep moving.
Firn holds the latest 1,024 strips of snow per visitor, about 25 seconds
with both skis down. After you close the map, short strips can catch up
in groups of up to three per tick. A long slide still gets its own turn.
Strips directly under your skis wait until you move clear. Each strip
that changes the snow is logged at the tick you actually felt it.

## Playing online with one friend

Desktop builds from this branch support private invites on macOS, Windows
and Linux. The 0.1.0 release predates this feature.

1. In **Private group**, choose **Create invite**, then **Copy invite**.
2. Send the 32-character code privately. Anyone with the code can take
   the guest spot when it is empty, including after your friend leaves.
3. Your friend chooses **Use invite**, pastes or types the code and
   selects **Join**. Both players can choose **Meet at Bell House** to
   start together on the same snow.

With the default transport, the invitation lasts up to an hour from
creation. The host can wait for a guest for up to 15 minutes at a time.
If either player loses an established connection, Firn can try to reconnect
to the same room up to twice. Host recovery requires a relay that supports
it and allows up to eight seconds to resume. Both skiers can continue
locally. The guest code gives no hosting access. Choosing **Disconnect**
ends the host's invitation. Create a fresh invite if recovery expires or
the relay restarts. There are no accounts.

In a one-to-one run, open **Watch replay** and choose **Friend** with
`C` or D-pad up. The chase camera and jump markers follow the other
skier. Press the same control again to cycle through your own views.
Free orbit and MP4 exports stay on your skier.

Firn keeps up to a minute of the poses you received in local memory.
You can scrub back to a stunt after your friend leaves. Gaps show your
own skier, and **Friend** appears only when the replay has friend poses.
The poses stay out of saved runs and clips.

Both clients make an outgoing gRPC call over HTTP/2 and TLS on port 443.
The invite contains no address. Cloudflare terminates each connection
and relays gameplay between the two clients. The relay can see the data,
including the skiers’ gear, conditions, poses and tracks. It does not
receive your local music, replay files or video clips. The room is held
in memory. It cannot restore a session after a restart.

The desktop transport is in `net/internet/grpc.rs`.

### Testing an invite without a window

In a desktop build, `--robot-invite-host SECONDS` and
`--robot-invite-join SECONDS` open the same connections as **Create invite**
and **Use invite**. Read the host’s first line (`INVITE <code>`) from a pipe.
Send only the code and a newline to each guest’s stdin pipe. Keep the code
out of logs. Keep the host running while guests take turns. Wait for the
guest spot to clear before starting the next guest with the same code.

## Direct connections

Local play uses a trusted home network. For an existing Tailscale network
on macOS or Windows, use the two Tailscale choices instead.

In **Private group**, choose **Host with Tailscale** and **Join with Tailscale**.
Each player enters the other player’s Tailscale IPv4 address. The command-line
equivalents are `--tailscale-host <joiner-ip>` and `--tailscale-join <host-ip>`.
Both computers need the same build and a trusted route between them.
Pick **Meet at Bell House** to match the starting point and conditions.

This is a separate connection mode. The game checks which local address
would reach the given peer, verifies the active tunnel interface and binds
to both that address and interface. Only the named peer can play. The
host listens on TCP 47811. A changed route ends the session. Tailscale
handles transport and peer access, which can include a relay. Direct
connections do not use invitation codes. Do not forward ports or give
a stranger access to your private network.

## Design notes from 2026-12-24

The following plan combines two proposals from Astra and Carbon. Public
play now uses one shared mountain. The other proposals below are historical
design notes. Private rooms still hold two invited players.

## Decided by Playtest, 2026-12-24

| What | Decision |
| --- | --- |
| Shape | Drop in, drop out. Unobtrusive free roam, plus parties and co-op on purpose |
| Hosting | Cloudflare |
| Default | Multiplayer is on |
| Tracks | You feel every other player's tracks, strangers included |

Players choose Shared, Party only or Solo. Whenever another skier is
present, their skis leave physical tracks.

## Decided by the agent, from what both designs agree on

- Each machine simulates only its own skier, at 1 kHz as today. Other skiers
  arrive as poses about 20 times a second and are drawn about 100 ms late.
- Players can bump each other or fall. A skier between you and the camera fades
  near the sightline so you can still see your own line.
- Strangers have no names, chat or voice. No arrival notices.
- At most 16 people per copy of a mountain. More people get another copy.
- A lost connection never stops, slows or resets the run. Others fade out, their
  tracks stay.
- Parties join by link or code. First two activities: Follow my line (one leads,
  the others ski the same tracks, then swap) and Session the feature (lap one
  jump or cliff together from a shared pin).

## Shared snow

A machine sends the cuts its skis make, not its snow. Per ski and 50 ms: where,
how deep on each side, how wide, heading, how much it slides, and whether the
crust broke, in about 12 bytes. The receiver joins them up and presses them into
its own `SnowTiles`.

`packed` and `scraped` keep the larger value and `broken` stays broken, so the
order in which cuts arrive does not matter for them. `loose` (berms) does depend
on order and may differ a little between machines.

Three things follow from feeling everyone's tracks:

1. **A late cut must not appear under your skis.** At 20 m/s, 100 ms is 2 m. A
   cut that arrives close to your own skis waits until you are past it.
2. **Run logs must record the cuts of others, with their tick.** Otherwise a
   logged run no longer skis again exactly.
3. **Tracks can make people fall, and a stranger can dig on purpose.** The depth,
   width and spacing of a received cut are limited to what a ski can do. If the
   robots fall clearly more on a tracked slope, the first remedies to try are no
   stranger's cuts within 12 m of a start or a jump's lip, then softer cuts from
   strangers.

## Underneath

One Worker finds or makes a room. One Durable Object per room passes poses on,
keeps the list of cuts for those who join later, and runs party rules. It does
no physics. Clients connect outward over encrypted gRPC. Players never see each
other's address.

The stream delivers in order, so one lost packet holds up the ones behind it.
If updates go quiet, a skier can still appear in the picture for a moment
while the game stops checking for contact. The trial uses an ordered connection too.

A machine shares a room only with the same mountain, weather and snow settings.
Otherwise it stays alone, silently.

### Cost

Prices read from Cloudflare's Durable Objects page on 2026-12-24: 1 million
requests and 400,000 GB-s a month included in the $5 plan, then $0.15 per million
and $12.50 per million GB-s, 20 incoming messages count as one request, sending
is free.

| People on at once, day and night | Ten to a room | A month |
| ---: | ---: | ---: |
| 10 | 1 room | $21 |
| 100 | 10 rooms | $94 |
| 1,000 | 100 rooms | $819 |

Four friends for two hours every day use 0.9 million requests and 55,000 GB-s, so
they stay inside the $5 plan if nothing else on the account uses the allowance.

## Stages

| Stage | What | Proof |
| --- | --- | --- |
| 1 | **Two Macs on one network.** `--host` and `--join ADDRESS`, standard library only, no server, no cost. Real skiers who shape a shared snow surface | The test harness can isolate network traffic from changes to the snow. With track physics isolated, the same input gives the same run, bit for bit. A cut never lands under your own skis. Tracks never join up across a gap, a restart or two skiers. A logged run with a partner skis again exactly. Falls of the robots on a slope with 12 tracks against a clean one. Then the player and a second person |
| 2 | Cost of 1, 8 and 15 others on this Mac | 60 frames a second holds at the player's window size |
| 3 | Cloudflare room, private. Needs the player's go and an independent security review | Two networks; join after an hour of skiing and see all of it; cut the connection mid-run |
| 4 | Parties: link or code, shared pin, join a friend uphill, the first two activities | Two people, start to finish |
| 5 | Strangers | Hide, block and Solo work, limits on received cuts hold, a decision on children's access |

## What stage 1 has so far

Two native clients can use **Ski together** on the title screen. One hosts,
the other enters the host's address, then both choose **Meet at Bell House**.
The command-line equivalents are `--host` and `--join ADDRESS`. Multiplayer starts
only when a player hosts or joins. Local Skiers run offline.

| Part | Where in `crates/firn-app/src` |
| --- | --- |
| Host, join, meet on Alderhorn and disconnect | `game/lobby.rs`, `ui/screens/together.rs` |
| The conversation: who speaks, when, and what the corner says | `net/mod.rs` |
| Bytes of a message, and every check on them | `net/wire.rs` |
| Local and Tailscale connections | `net/tcp.rs` |
| Shared mountain and each visiting skier | `net/mountain.rs`, `net/visitor.rs` |
| Invite handling and relay transports | `net/internet.rs`, `net/internet/` |
| When and where the other skier is drawn | `net/partner.rs` |
| Tracks: cut them out of the poses of the skis, press them into the snow | `cuts.rs`, `ride/guest.rs` |
| Send tracks, count them, ask again for lost ones, and the limits | `net/tracks.rs` |
| The snow the other skier throws | `net/spray.rs` |
| What makes two worlds the same | `game/company.rs` |
| The line in the corner and the arrow | `ui/screens/company.rs` |
| A network inside one program, for tests and pictures | `net/pretend.rs` |
| Two robots over a real connection without a window: `--robot SECONDS` | `net/robot.rs` |

- **What is sent.** A greeting every 2 s: version, a number for the mountain and
  its snow, the mountain's id, weather, skis and clothes. 20 times a second a
  pose: at most 471 bytes. With tracks, four 11 s simulations sent 7.35–8.33 kB/s.
  No name.
- **Tracks.** Each game cuts the track of its own skis out of their poses and sends
  the pieces in numbered messages. The other side says up to which number it has
  everything. A live packet can repeat up to three unconfirmed cuts where
  there is space. A stalled count after 250 ms restarts sending from the
  first missing cut. A silent peer gets a retry after 500 ms. The last ten
  seconds are kept for that. What somebody skied before the two met is not sent, because
  nobody could check it. While the player is in a menu, up to ten minutes of tracks wait.
  When the friend leaves, what still waits is dropped, and what is pressed stays. One piece is pressed before each
  tick, from the tail to the tip of the ski and less deep where the tip bends up. Pieces
  never join across a jump, a fall or a new run. Loose snow beside a track is not sent.
- **Shared snow.** Tracks from local skiers and friends change the snow. A run
  records when the skis pressed each cut so it replays without the other skier.
- **Never under your own skis.** A piece within about 2.2 m of your skis waits until
  you are away from it.
- **Limits on tracks.** A piece counts only if all its skis lie within 8 m of the way of
  the friend: the straight lines between the poses that were also shown, of the last ten
  seconds. There is no line across another start or a way that is faster than 80 m/s by
  either clock. As soon as one of the two changes the world, or the connection ends, that
  way and the pieces that wait are dropped. At most 25 pieces a second count, with 100 to
  spare, and neither calling again nor another world refills that. The rest is left out,
  which would show as a gap in the friend's track. A piece is at most 5 m long, and turns
  by 1.6 rad at most. No cell outside of the map is pressed, and none deeper than skis get
  in the snow of that very cell. That takes 17 to 124 µs a piece on a test Mac. A long slide
  sideways makes the next piece wait, so one tick has little work (4.4 ms for one of 4.9 m,
  and then nothing for 13 ticks). Of the lines that are drawn, 1,000 are kept in a
  square of 6.4 m and 200,000 in all, the newest ones. A message that cannot be read ends
  the conversation. 270,000 made-up pieces dug 0.6 m at the deepest, in snow where that is
  the limit.
- **Run logs** hold the friend's pieces with the tick before which each was pressed,
  and also when all tracks were cleared. `--review` skis such a
  run of the same build again bit for bit, also with pauses. Pieces in a log are at most as long and as deep as
  any skis make them, and the snow table has to make sense, or the log is refused. A log
  stops at the last complete frame that fits within 128 MiB. A run records
  incoming tracks and the change in velocity from a bump at the affected tick.
  Another player's pose and outfit stay out of the file.
- **Contact.** Each game checks where the jackets of two skiers met between
  frames, using their shoulders and hips. Crossing ski tips alone is fine.
  Your game moves your skier. It never accepts a force from the other machine.
  It estimates the other skier's position from recent poses. When a friend
  acknowledges your tracks, the round trip helps time a close pass even if
  your clocks disagree. If they give way first, a light brush can use the
  speed just before they slowed. The jackets still have to meet here.
  The two games can disagree, especially on a glancing hit with a slow connection. New
  arrivals have to separate before contact counts. Practice partners and passing
  skiers can bump you too. A passing skier you hit leaves the timed line and
  reacts on your machine alone. Other players still see the scheduled run.
- **Spray.** Worked out on this side from how the friend's skis move and how deep they
  are: 30 times a second for each ski up to 25 m from the camera, 12 times up to 70 m, and
  none beyond.
- **When it is drawn.** By the sender's own clock, 100 ms late plus what the
  network needs, at most 250 ms. A gap is bridged for 0.15 s, then the skier
  fades out within 0.35 s and comes back when poses do. On a close approach the
  picture eases towards the position used for contact. After a brush it
  leaves room for both jackets while the next poses arrive. Nearer than 1 m to the
  line from the camera to your own skier they fade, and are gone at 0.5 m. For the
  lines from bone to bone, as they are drawn, that is 1 and 0.45 m. In poses that
  skiers take, no part of the mesh is farther than 0.35 m from those lines. That does
  not hold for every pose somebody could make up. A test takes 400 made-up ones that
  pass the checks, with skis as bent as is let in, and measures the edges of all
  triangles of whatever is still drawn: they stay 12 cm away from the line from the
  camera to your own skier. That is with the Carver ski, the clothes a game starts
  with and two of the detail levels, the middle and the far one. The insides of the
  triangles, other skis, clothes and details are not measured.
- **Another mountain or other snow.** The two do not meet, and the corner says
  where the other one is. The connection stays, and they meet once both are in
  the same place. The host does not decide for the guest.
- **Which network for local play.** The one this Mac uses for everything that has no way of its own,
  and only if its address there is a private IPv4 one. Local play refuses 100.64.0.0/10.
  Use the separate Tailscale option for a tunnel. The host listens on
  that one address and on no other. Both sides talk only to an address that shares
  the first 22 bits with their own. Before each call the guest also asks the system
  which of its addresses that call would leave from, which sends nothing, and does not
  call if it is another one. It checks that once more when the connection stands. The
  size of the network cannot be asked for without a new dependency or `unsafe`, and
  some home routers give out networks of 22 bits. The address is given in numbers,
  because looking up a name can take any time and asks other machines.
- **What that does not cover** (open points). None of this proves that a connection
  stays in the house. A VPN that all traffic goes through and that gives out
  private addresses counts as the network. So does one that uses the same private
  addresses as the home network, if the system gives the call the home address and
  still sends it through the VPN. The way can change between the question and the call,
  and then the first handshake goes out before the second check ends it. The guest's
  own packets are kept from passing routers only after that handshake. A home network larger than 22 bits only
  works for near addresses. If a router stands between two addresses that look like
  neighbours, the guest's first packets can pass it. The host's answers cannot, as
  they have a time to live of 1, so no connection comes about.
- **Limits.** At most 512 bytes a message, 256 waiting messages, and 200 messages a
  second with 600 to spare, which calling again does not refill. A frame looks at 64
  of them. A joint is at most 2 m from the middle of the body, a ski 0.6 m from its
  boot, and a lost ski 1 km away. A ski bends 0.8 m and twists 0.7 rad at most, and
  0.2 from one of its 17 points to the next; in 27 minutes of robots, most of them with
  falls, it was 0.58, 0.49 and 0.15. A message that breaks a rule ends the
  conversation in the network's thread, before the game sees it. Other clothes or skis are made every 5 s at the
  most, because their meshes take a few milliseconds. Someone new is not seen before
  their own are made.
- **Who gets the place, and who loses it.** Up to 32 callers, eight from one address,
  have a second each to greet. If more come, the one who has waited longest goes. The
  first who greets is the guest, and new callers are hung up on until the place is free
  again. A second after calling a greeting counts for nothing. A game of another version
  is told so and never gets the place, and its corner keeps saying that the two games are
  different versions. A guest who has not
  greeted again for 8 s is let go, whatever else they send; a game that runs greets
  every 2 s. So is one of whom nothing comes for 5 s. The network's own thread keeps
  this time, so a hidden window changes nothing. The guest calls again every second.
  Leaving the game waits for that thread, about a second at most.
- **Not encrypted, and no password.** Anyone on the same network could join a
  hosted game and keep everybody else out. That takes little: the same greeting, sent
  again every few seconds, is enough, without ever showing a skier. All else they can
  do is show one. What messages made to be costly add to a frame is not measured.
  For a home network that is fine; stage 3 needs more.

### Measured on a test Mac, 2026-12-24

Pretend network in the tests, 625 frames each (187 after the silence), one run
each, against where the other skier really was at the moment shown:

| Case | Behind | Body off, median / 99 % / worst | Jump between frames, 99 % / worst |
| --- | --- | --- | --- |
| Even network | 116 ms | 0.4 / 0.7 / 0.9 mm | 1.1 / 1.3 mm |
| 5 to 65 ms late, uneven | 129 to 145 ms | 0.4 / 0.7 / 0.8 mm | 1.1 / 1.3 mm |
| The same, wild steering | 129 to 145 ms | 0.4 / 1.3 / 4.3 mm | 4.0 / 7.7 mm |
| With a fall | 116 ms | 0.4 / 6.2 / 129 mm | 19 / 65 mm |
| After a silence of 2 s | 116 to 166 ms | 0.5 / 0.7 / 0.7 mm | 1.1 / 1.2 mm |

The big misses are the instant of an impact, which falls between two poses.

A frame with the other skier 3 m away costs about 0.03 to 0.05 ms more on the
graphics chip (median 7.45 against 7.41 ms and 7.44 against 7.41 ms, 3024 × 1964, two
runs of 1,440 pairs of frames). The drawing on the processor differs by less than the
runs do. Listening, speaking and moving the other skier takes 0.03 ms a frame, 95 of
100 below 0.04 ms, over the pretend network. Over a real connection between two
programs on one busy Mac it was 0.05 to 0.08 ms on average and 1.5 ms at worst.

Your own run is the same bit for bit with and without a partner
(`a_run_is_the_same_bit_for_bit_with_and_without_company`).

Two programs on one Mac, over its address on the network, one killed after 16 s and
started again: the host skied on, lost the other skier, and had them back.

**Why one try showed 99 of 100 pictures below 111 mm and another below 17 mm.** Because
of friends who leave, not because of the load. When nothing new comes, the picture glides
to a stop in 0.15 s and fades, and those frames are far from "straight on at the last
speed", which is what the robot compares with. Host's side, 60 s each:

| Two robots on a test Mac | Load average | All frames, 99 % | Skiing only | Nothing new |
| --- | --- | --- | --- | --- |
| Nobody leaves, twice | 10 and 19 | 19.8 and 16.3 mm | 19.3 and 16.1 mm | 24 and 21 frames |
| Friend killed three times, twice | 10 | 97.4 and 84.0 mm | 17.4 and 13.9 mm | 60 and 61 frames, up to 227 mm |
| Nobody leaves, two busy programs for each core | up to 159 | 35.1 mm | 34.5 mm | 34 frames |

Three departures are about 2 of 100 frames, just enough to move the 99 % mark. Load
alone doubles it. Single frames are off by up to 0.46 m when one game stalls for
0.1 s, which also happened once without extra load.

**The same snow on both Macs.** Two games, 15 s of skiing, one of four messages lost, the
rest 5 to 65 ms late, and 3 s of silence. All tracks but the last one or two pieces of a
ski arrive (324 of 325, 348 of 349, 235 of 235, 347 of 349, 296 of 296, 309 of 309). What
the depths differ by, beyond what the cells next to them explain:

| Run | Half of the cells | 90 % | 99 % |
| --- | --- | --- | --- |
| Turns on a groomed run | 1.4 mm | 17 mm | 40 mm |
| Wild steering | 1.6 mm | 17 mm | 40 mm |
| Turns in powder, tracks up to 0.3 m deep | 0.0 mm | 9 mm | 56 mm |

So it is the same track to the eye and under the skis, not the same bits.

**Falls.** 40 robots of each kind for 15 s, on a clean slope and on one with 12 tracks:
steady turns and gliding 0 and 0, wild steering 20 and 20 on groomed snow, 3 and 3 in
powder. Speeds differ by 0.5 m/s at most.

**Two skiers in soft snow.** Storm day, the softest open slope of Firn, 3024 × 1964, 12
rounds of 6 s in each of two runs. Your own skier throws 4.9 kg/s there and the friend
2.5 kg/s. In the powder of the Test Hill one skier throws about 14 kg/s, so this is not
the thickest snow there is; a friend there has not been measured.

| Graphics chip | Mean | Dearest second |
| --- | --- | --- |
| Alone | 8.04 and 8.04 ms | 8.16 and 8.18 ms |
| Friend without spray | 8.11 and 8.08 ms | 8.35 and 8.34 ms |
| Friend with spray | 8.15 and 8.13 ms | 8.34 and 8.31 ms |

So the friend costs about 0.1 ms, their spray about half of that. The drawing on the
processor differs by less than the two runs do.

### Weak so far

- **Two real Macs have not been tried.** This MacBook and the test Mac were on two
  different networks. macOS may also ask to let the game use the local network.
- When the other skier is right beside you, their tracks wait, so their skis are partly
  under your untouched snow for that time.
- Loose snow beside a track is not shared.
- Real pieces of track can be refused, and then the friend's track has a gap. On a network
  that lost one message of four and was silent for three seconds, 64 robots lost 64 of
  17,305 pieces that way (0.4 %), 2 to 15 in a row, nearly all of them robots that steer
  wildly. Another 1,072 were made before the first pose had come, and are left out on
  purpose.
- Known, and left for later: the memory for the lines of the friend's tracks (some 10 MB
  at most by the count of lines) was not measured with many squares that hold few lines.
  The pieces that wait in a pause fill up sooner than after ten minutes if somebody sends
  as many as are let in.
- What the friend throws is 0.6 to 1.4 times what the solver throws at home.
- The number for the world covers the mountain's data and the weather settings,
  not the finished ground. Two different versions of the game with the same
  message version could disagree about the ground.

## Still open

- Whether tracks feel fair to two people. Only robots have skied over them.
- How fast a stranger's tracks should heal, and when a mountain gets fresh snow.
- What friends on different mountains see, now that there will be a dozen.
