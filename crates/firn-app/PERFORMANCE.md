# Mountain renderer on Apple M2 Max

Release build 58ec230 on the shared Mac using Metal, 4× MSAA and the 3024×1964 built-in display resolution or 1920×1080 offscreen. Each process loaded seed 27 from cache with Bluebird Powder, then rendered the powder camera and advanced DemoSim at 60 Hz in chase view. The process used a fixed scale of 1.0 and the normal particle count for its tier. Runs interleaved High at full resolution, Medium at full resolution and High at 1080p. This worktree ran no other builds or tests during these measurements. Other activity on the shared Mac was uncontrolled.

Frame times in ms include the rider, camera, clipmap uploads, drawing and a blocking wait for GPU completion. Percentiles use nearest rank. They exclude loading, the still, 30 warm-up frames, PNG encoding and window presentation. The p95 range and sample standard deviation describe variation across runs. Memory is the highest process footprint from /usr/bin/time -l.

| Configuration | Runs | Frames | p50 | p95 | p99 | Min run p95 | Max run p95 | SD run p95 | Sim p95 | Fill p95 | Worst tick µs | Peak MB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| high-1920x1080 | 30 | 2880 | 6.249 | 10.675 | 13.943 | 6.030 | 17.497 | 2.935 | 0.305 | 1.561 | 2085.209 | 564.217 |
| high-3024x1964 | 30 | 2880 | 10.122 | 16.751 | 18.307 | 9.720 | 20.496 | 3.165 | 0.305 | 1.583 | 2499.459 | 884.016 |
| medium-3024x1964 | 30 | 2880 | 8.755 | 15.430 | 17.316 | 8.283 | 21.056 | 3.082 | 0.335 | 1.736 | 1183.625 | 858.015 |

Full-resolution High missed the 16.6 ms p95 budget by 0.151 ms. In that configuration, 167 of 2,880 frames exceeded 16.6 ms, and 10 of 30 runs exceeded the budget at p95. The full-resolution Medium and 1080p High series both came in below 16.6 ms at p95. All three stayed below 1.5 GB peak process footprint and 4 ms p95 for the demo rider.

The two frozen draws differed by more than one RGB code value in 2 of 90 benchmark stills. Those two pairs differed at 9 and 66 pixels, with maximum channel differences of 8 and 9 respectively. The capture command logged the difference and saved the second draw in every run.

## Comparison with the initial series

Before the fog optimization, build `171a5fc` used the same path and sample sizes. Full-resolution High recorded a frame p95 of 16.634 ms, Medium 12.488 ms and High at 1080p 11.390 ms. The full-resolution median for ambient occlusion and shafts was 2.043 ms on High and 1.082 ms on Medium. Build `58ec230` skips shadow queries where the maximum shaft contribution is below 1/4096 in linear light. Other builds and tests overlapped part of the initial series, so changes in wall time cannot be attributed solely to that optimization.

## GPU intervals in ms

At 3024×1964, each tier yielded 720 timestamp samples per pass. Each run collected 24 unsmoothed samples on frames 7–30 before measuring wall time. Pass intervals overlap on this Metal adapter and should not be summed. Forward includes the sky, ranges, terrain and character. Zero indicates an inactive pass, including the cached grade LUT after the initial frame.

| Pass | High p50 | High p95 | High p99 | Medium p50 | Medium p95 | Medium p99 |
| --- | --- | --- | --- | --- | --- | --- |
| near shadow | 0.252 | 0.332 | 1.625 | 0.216 | 0.247 | 1.427 |
| far shadow | 0.273 | 0.353 | 1.631 | 0.257 | 0.315 | 0.891 |
| prepass | 0.377 | 0.538 | 2.541 | 0.356 | 0.519 | 1.548 |
| forward | 4.495 | 6.920 | 7.785 | 3.809 | 6.240 | 7.537 |
| grooves | 0.025 | 0.036 | 1.236 | 0.025 | 0.037 | 0.922 |
| ambient + shafts | 1.233 | 1.668 | 3.409 | 0.791 | 0.989 | 2.022 |
| spawn | 0.009 | 0.013 | 0.087 | 0.008 | 0.013 | 0.190 |
| spray | 4.781 | 8.317 | 9.286 | 3.922 | 6.420 | 7.581 |
| bright | 4.528 | 8.087 | 9.674 | 3.869 | 6.520 | 7.594 |
| down 1 | 4.536 | 8.349 | 9.687 | 3.880 | 6.541 | 7.616 |
| down 2 | 4.534 | 8.383 | 9.628 | 3.876 | 6.621 | 7.622 |
| down 3 | 4.532 | 8.351 | 9.595 | 3.874 | 6.761 | 7.627 |
| down 4 | 4.512 | 8.319 | 9.580 | 3.869 | 6.866 | 7.632 |
| up 4 | 4.507 | 8.314 | 9.474 | 3.867 | 6.921 | 7.994 |
| up 3 | 4.504 | 8.306 | 9.544 | 3.852 | 6.907 | 8.007 |
| up 2 | 4.504 | 8.346 | 9.559 | 3.852 | 6.899 | 7.947 |
| up 1 | 4.520 | 8.422 | 9.700 | 3.866 | 6.956 | 8.004 |
| grade | 5.409 | 9.984 | 11.139 | 4.769 | 8.266 | 9.848 |
| splat | 0.048 | 0.064 | 0.172 | 0.000 | 0.000 | 0.000 |
| light powder | 0.145 | 0.201 | 1.272 | 0.000 | 0.000 | 0.000 |
| march | 4.691 | 7.414 | 8.552 | 0.000 | 0.000 | 0.000 |
| composite | 4.777 | 7.662 | 9.083 | 0.000 | 0.000 | 0.000 |
| bake grade | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |

Reproduce a single trial from the workspace root with the following commands.

```sh
cargo xtask world
cargo xtask capture powder --size 3024x1964 --tier high --frames 96 --out evidence/6/high
cargo xtask capture powder --size 3024x1964 --tier medium --frames 96 --out evidence/6/medium
cargo xtask capture powder --size 1920x1080 --tier high --frames 96 --out evidence/6/1080
```

This is a renderer benchmark on a fixed demo path. Section 15 also calls for four recorded physical descents, tick allocations and browser measurements. Those remain unverified.
