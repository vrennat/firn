# Mountain renderer on Apple M2 Max

Release build `350aad3` on the shared Mac, Metal, 4× MSAA, fixed render scale 1.0 and normal particle count for each tier. Each process loaded the cached seed 27 world in Bluebird Powder, rendered a still, then advanced DemoSim at 60 Hz in chase view. The three configurations ran in rotation. No build or test ran concurrently from this worktree. Load from other work on the Mac was uncontrolled.

Full-resolution High met the 14 ms target in the final 30-run series at 13.028 ms p95. Across all 90 High runs at that size, 66 met the target and pooled p95 was 21.530 ms. Peak process footprint across the three series was 673.154 MB.

## Frame times in ms

Time includes fixed ticks, camera, animation, clipmap updates, drawing and a blocking wait for GPU completion. The 30 warm-up frames, still, loading, encoding and window presentation are excluded. Percentiles use nearest rank over the pooled frames. The range and sample standard deviation describe the 30 individual run p95 values. Peak memory is the highest process footprint from `/usr/bin/time -l`.

| Tier and size | Runs | Frames | p50 | p95 | p99 | Min run p95 | Max run p95 | SD run p95 | Sim p95 | Fill p95 | Worst tick µs | Peak MB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| high-3024x1964 | 30 | 2880 | 8.439 | 38.913 | 57.884 | 8.452 | 68.307 | 16.652 | 0.339 | 1.668 | 20581.792 | 672.941 |
| medium-3024x1964 | 30 | 2880 | 7.807 | 28.823 | 43.042 | 7.395 | 55.784 | 11.582 | 0.319 | 1.566 | 3247.125 | 652.985 |
| high-1920x1080 | 30 | 2880 | 6.633 | 22.756 | 36.508 | 5.377 | 49.287 | 11.570 | 0.326 | 1.545 | 8101.875 | 487.523 |

Full-resolution High had 381 of 2,880 frames over 14 ms. In 23 of 30 runs the run p95 met the 14 ms target. Peak process footprint fell from 884 MB in the previous series to 673 MB.

Run p95s rose sharply in rounds 27–30 across all three configurations. The Mac reported a one-minute load average of 164.72 just after the series. This association alone cannot identify the cause. All samples are retained. Median run p95s were 10.409 ms for High and 9.560 ms for Medium at full resolution, and 9.644 ms for High at 1080p. The pooled frame p95 missed the target.

The prior full-resolution High series at `58ec230` measured 10.122 / 16.751 / 18.307 ms at p50 / p95 / p99 with the same sample sizes. The MSAA color attachment is now transient, dirty patches use direct tile addressing, and the shaders avoid redundant shadow, contact and bloom samples. Changes to the scene and concurrent machine load prevent isolating each change's effect on frame time.

## GPU pass intervals in ms at 3024×1964

Each tier has 720 raw samples per pass, collected separately on warm-up frames 7–30 using the moving renderer. The intervals overlap on Metal and cannot be summed. Forward includes sky, terrain, ranges, skier and props. Zero indicates an inactive pass, including the grade LUT bake after the initial draw.

| Pass | High p50 | High p95 | High p99 | Medium p50 | Medium p95 | Medium p99 |
| --- | --- | --- | --- | --- | --- | --- |
| near shadow | 0.226 | 0.434 | 7.273 | 0.206 | 0.372 | 1.803 |
| far shadow | 0.248 | 0.894 | 7.072 | 0.229 | 0.386 | 1.752 |
| prepass | 0.346 | 1.924 | 7.585 | 0.333 | 0.773 | 6.311 |
| forward | 3.118 | 10.723 | 18.021 | 2.722 | 6.318 | 12.501 |
| grooves | 0.036 | 0.183 | 6.458 | 0.036 | 0.188 | 2.422 |
| ambient + shafts | 1.044 | 5.083 | 7.938 | 0.705 | 1.552 | 6.800 |
| spawn | 0.009 | 0.026 | 0.471 | 0.009 | 0.019 | 0.327 |
| spray | 3.448 | 14.348 | 22.164 | 3.398 | 8.252 | 16.860 |
| bright | 3.195 | 16.986 | 24.971 | 3.329 | 10.741 | 17.838 |
| down 1 | 3.199 | 17.044 | 25.041 | 3.341 | 10.891 | 18.973 |
| down 2 | 3.195 | 18.188 | 26.339 | 3.338 | 11.715 | 19.249 |
| down 3 | 3.194 | 18.262 | 26.284 | 3.340 | 11.747 | 19.802 |
| down 4 | 3.180 | 17.785 | 25.755 | 3.335 | 11.749 | 19.799 |
| up 4 | 3.176 | 17.858 | 25.713 | 3.332 | 11.715 | 19.794 |
| up 3 | 3.172 | 17.860 | 25.669 | 3.302 | 11.237 | 19.673 |
| up 2 | 3.173 | 17.343 | 26.199 | 3.299 | 11.231 | 19.811 |
| up 1 | 3.193 | 17.541 | 27.670 | 3.314 | 11.245 | 19.841 |
| grade | 3.944 | 18.250 | 29.539 | 4.079 | 13.318 | 22.206 |
| splat | 0.067 | 0.117 | 0.144 | 0.000 | 0.000 | 0.000 |
| light powder | 0.158 | 0.326 | 0.818 | 0.000 | 0.000 | 0.000 |
| march | 3.372 | 11.456 | 23.723 | 0.000 | 0.000 | 0.000 |
| composite | 3.456 | 14.579 | 25.383 | 0.000 | 0.000 | 0.000 |
| bake grade | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |

## Full-resolution High repeats

Two more series ran High alone with unchanged settings. The first repeat missed 14 ms p95 in its first 12 runs, then met it in the remaining 18. The second repeat tested whether that held over a fresh 30 launches as load eased. Each series includes 2,880 timed frames and 720 separate GPU intervals per pass. The last column counts runs with p95 at or below 14 ms.

| Series | Frame p50 | Frame p95 | Frame p99 | Median run p95 | Min run p95 | Max run p95 | SD run p95 | Runs on target |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Rotating | 8.439 | 38.913 | 57.884 | 10.409 | 8.452 | 68.307 | 16.652 | 23 / 30 |
| Repeat 1 | 8.654 | 21.259 | 24.883 | 9.303 | 8.563 | 29.092 | 7.086 | 18 / 30 |
| Repeat 2 | 8.545 | 13.028 | 15.211 | 9.764 | 8.866 | 16.196 | 2.265 | 25 / 30 |
| Combined | 8.560 | 21.530 | 45.137 | 9.940 | 8.452 | 68.307 | 10.687 | 66 / 90 |

Repeat 1 had 548 frames over 14 ms. Simulation p95 was 0.361 ms, clip fill p95 was 1.839 ms, the longest tick was 4047.7 µs and peak footprint was 673.154 MB.

Repeat 2 had 69 frames over 14 ms. Simulation p95 was 0.304 ms, clip fill p95 was 1.284 ms, the longest tick was 2580.1 µs and peak footprint was 672.040 MB. The one-minute load average sampled after each run ranged from 23.96 to 42.47. All 90 full-resolution High PNGs matched across the three series. The combined p95 missed 14 ms.

## GPU intervals for the High repeats in ms

| Pass | Repeat 1 p50 | Repeat 1 p95 | Repeat 1 p99 | Repeat 2 p50 | Repeat 2 p95 | Repeat 2 p99 |
| --- | --- | --- | --- | --- | --- | --- |
| near shadow | 0.228 | 0.796 | 2.198 | 0.226 | 0.291 | 0.363 |
| far shadow | 0.263 | 1.282 | 2.628 | 0.247 | 0.325 | 0.417 |
| prepass | 0.362 | 1.018 | 3.127 | 0.349 | 0.441 | 0.589 |
| forward | 3.228 | 6.886 | 8.231 | 3.160 | 4.598 | 4.788 |
| grooves | 0.037 | 0.092 | 0.346 | 0.036 | 0.055 | 0.240 |
| ambient + shafts | 1.094 | 1.643 | 2.353 | 1.054 | 1.268 | 1.436 |
| spawn | 0.010 | 0.042 | 0.104 | 0.009 | 0.012 | 0.027 |
| spray | 3.550 | 8.337 | 10.552 | 3.528 | 4.911 | 5.412 |
| bright | 3.281 | 8.003 | 10.213 | 3.272 | 4.622 | 5.015 |
| down 1 | 3.287 | 8.058 | 10.271 | 3.283 | 4.639 | 5.032 |
| down 2 | 3.288 | 8.104 | 10.320 | 3.280 | 4.639 | 5.037 |
| down 3 | 3.289 | 8.094 | 10.355 | 3.281 | 4.636 | 5.022 |
| down 4 | 3.247 | 7.516 | 10.343 | 3.202 | 4.623 | 5.011 |
| up 4 | 3.233 | 7.516 | 10.348 | 3.195 | 4.604 | 5.008 |
| up 3 | 3.226 | 7.435 | 10.408 | 3.192 | 4.604 | 5.009 |
| up 2 | 3.228 | 7.435 | 10.442 | 3.196 | 4.610 | 5.015 |
| up 1 | 3.245 | 7.826 | 10.367 | 3.213 | 4.655 | 5.108 |
| grade | 4.020 | 9.915 | 12.357 | 3.977 | 5.467 | 5.999 |
| splat | 0.069 | 0.153 | 0.325 | 0.067 | 0.086 | 0.102 |
| light powder | 0.163 | 0.845 | 2.473 | 0.157 | 0.201 | 0.257 |
| march | 3.469 | 7.952 | 9.984 | 3.435 | 4.823 | 5.103 |
| composite | 3.556 | 8.229 | 10.497 | 3.533 | 4.915 | 5.286 |
| bake grade | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |

## Frozen stills

On the summit panoramas, replacing the terrain fragment output with a flat triangle ID produced matching images across nine diagnostic launches. Showing the fractional part of interpolated position alone reproduced channel differences up to 172 codes. Removing MSAA still produced differences up to 71 codes. This isolates a problem with interpolated terrain attributes on this adapter. It does not establish an internal Metal scheduling mechanism.

Stills now reconstruct the attributes at the pixel ray from flat corner IDs. Interactive rendering and timed frames keep hardware interpolation. Coverage and the surface shading functions are shared, though the still path clamps weights at partly covered boundaries. The image comparison uses two draws and always saves the second.

Each pair of draws matched exactly in the 26 final 1920×1080 scenes and the sled check. All 150 benchmark pairs also had zero RGB difference. Within each tier and resolution, the PNGs were byte-identical across independent launches on this Mac.

## Reproduction

Run once from the workspace root to build the cache, then repeat the three capture commands 30 times with separate destinations. For each High repeat, run the first capture command alone 30 times.

```sh
cargo xtask world
cargo xtask capture powder --size 3024x1964 --tier high --frames 96 --out evidence/6/high
cargo xtask capture powder --size 3024x1964 --tier medium --frames 96 --out evidence/6/medium
cargo xtask capture powder --size 1920x1080 --tier high --frames 96 --out evidence/6/1080
```

This measures the renderer on a fixed demo path. The four physical descents in SPEC section 15, allocation counts in the physical tick, browser budgets and startup budgets remain unverified.
