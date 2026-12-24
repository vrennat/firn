# Multiplayer

State: decided, not built. The two-Mac trial (stage 1) starts once the sessions
of 2026-12-24 are merged. Nothing is online, and putting anything online needs
The player's go first.

Two independent designs (Astra and Carbon, 2026-12-24) were compared. This is
the combined plan.

## Decided by Playtest, 2026-12-24

| What | Decision |
| --- | --- |
| Shape | Drop in, drop out. Unobtrusive free roam, plus parties and co-op on purpose |
| Hosting | Cloudflare |
| Default | Multiplayer is on |
| Tracks | You feel every other player's tracks, strangers included |

Both of the last two are starting points ("the way to go to start") and stay
switches: Shared, Party only or Solo, and tracks Felt or Seen.

## Decided by the agent, from what both designs agree on

- Each machine simulates only its own skier, at 1 kHz as today. Other skiers
  arrive as poses about 20 times a second and are drawn about 100 ms late.
- Nobody collides, friends included. Another skier fades out when close.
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
no physics. Clients connect outward over an encrypted WebSocket, which browsers
can use too. Players never see each other's address.

A WebSocket delivers in order, so one lost packet holds up the ones behind it.
That is acceptable because nothing collides and drawing lags 100 to 200 ms
anyway. The trial uses a plain ordered connection for the same reason.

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
| 1 | **Two Macs on one network.** `--host` and `--join ADDRESS`, standard library only, no server, no cost. Real skiers, felt tracks, a switch between Felt and Seen | Same input with traffic but tracks set to Seen gives the same run, bit for bit. A cut never lands under your own skis. Tracks never join up across a gap, a restart or two skiers. A logged run with a partner skis again exactly. Falls of the robots on a slope with 12 tracks against a clean one. Then the player and a second person |
| 2 | Cost of 1, 8 and 15 others on this Mac | 60 frames a second holds at the player's window size |
| 3 | Cloudflare room, private. Needs the player's go and an independent security review | Two networks; join after an hour of skiing and see all of it; cut the connection mid-run |
| 4 | Parties: link or code, shared pin, join a friend uphill, the first two activities | Two people, start to finish |
| 5 | Strangers | Hide, block and Solo work, limits on received cuts hold, a decision on children's access |

## Still open

- Whether tracks feel fair at 20 updates a second in a hard stop, where a ski
  sweeps sideways. If they look stepped, send 30.
- How fast a stranger's tracks should heal, and when a mountain gets fresh snow.
- What friends on different mountains see, now that there will be a dozen.
