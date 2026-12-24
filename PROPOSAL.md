# Firn · skier stability on drop 6

## Baseline

I reproduced the failure at `817889b` with the unmodified test below. One deterministic 15 s script per pattern on the same mountain, default settings, snapshots at 60 Hz. These are paired scenarios, not independent samples of mountains or players.

```sh
nice cargo test --release -p firn-app --lib turning_does_not_spin -- --ignored --nocapture
```

All 11 patterns failed. The test's "falls" counts transitions out of Skiing, including Airborne. Its peak skid is relative to horizontal travel above 2 m/s horizontal speed. Its chest angle compares the horizontal projections of the sum of the two boot forward vectors and the upper body's forward vector. When the skis point apart or the torso bends far forward, those projections can be very short.

| Input | Peak skid ° | Max turns | Across s | Chest ° | Falls reported |
|---|---:|---:|---:|---:|---:|
| no stick | 167 | 0.5 | 0.1 | 163 | 1 |
| hold 0.2 | 15 | 0.0 | 0.0 | 65 | 1 |
| hold -0.2 | 10 | 0.0 | 0.0 | 106 | 1 |
| hold 0.5 | 14 | 0.0 | 0.0 | 63 | 1 |
| hold -0.5 | 13 | 0.0 | 0.0 | 38 | 1 |
| hold 1 | 21 | 0.1 | 0.0 | 78 | 1 |
| hold -1 | 179 | 0.8 | 0.2 | 118 | 1 |
| wave 0.4 | 21 | 0.1 | 0.0 | 54 | 1 |
| wave 1 | 7 | 0.0 | 0.0 | 43 | 1 |
| tap 1 | 18 | 0.1 | 0.0 | 62 | 1 |
| tap -1 | 11 | 0.0 | 0.0 | 147 | 1 |
