# Mutation testing

Use [cargo-mutants](https://mutants.rs/) to check one rule at a time. It makes
small changes to Rust code in a scratch copy, then runs the tests against each
change. This is a local check, separate from `cargo xtask ci`.

From the workspace root, install the tool locally once and put it on the path
for the shell running the checks.

```sh
cargo install --root .tools --locked --version 27.1.0 cargo-mutants
export PATH="$PWD/.tools/bin:$PATH"
```

Try forcing `Pop::begun` to return `true` and then `false`. Both changes
should fail the test for a single push. Read the failing assertions under
`target/mutants.out/log/`.

```sh
env -u CARGO_TARGET_DIR cargo mutants -j 1 --jobserver-tasks=2 -p firn-sim \
  -f crates/firn-sim/src/skier/pop.rs -F 'Pop::begun' --cargo-arg=--lib -- skier::pop::
```

Keep Cargo's build output inside each scratch copy. With a shared absolute
`CARGO_TARGET_DIR`, Cargo reused a binary with steering disabled for the next
run's baseline. The `env -u` here clears the override for one command. If
you need a particular build volume, use a fresh directory on it for each run.

## Red, then green

1. Run the unchanged tests. Check that the name filter actually selected
   the tests you meant to exercise.
2. Run mutations. Pick a surviving change that would affect a skier. Read its
   diff under `target/mutants.out/diff/` and the tests run in the matching log.
3. Write the smallest test that expresses the rule. If the game already breaks
   it, see the test fail before fixing the game. Otherwise run the mutation
   again and check that the new test fails for the right reason.
4. Check the test passes on correct code. Repeat the same mutation run and
   compare `missed.txt` and `caught.txt`. Use `-o target/before` and
   `-o target/after` to keep both reports.
5. Run `cargo xtask ci` on the working tree.

For a simulation check, assert that the skier reached the event under
test. Two stationary skiers can agree perfectly on a replay. Use a fixed
step budget for waits such as reaching a lip or landing. In the simulation
integration tests, `ski_until` counts calls even if the clock stops. When
inputs first differ after an identical approach, clone the full simulation
at that point and keep a separate approach for each hill and starting speed.

To try this in a disposable copy, run the two tests below, then empty
the body of `Sim::step` in `crates/firn-sim/src/sim.rs` and rerun them.
The replay should report that the turn never started. The jump should
fail after 3,000 steps waiting for the lip. Check that both assertions
failed, then restore the method and check that both tests pass.

```sh
cargo test --locked -p firn-sim --test all -- --exact \
  sim::a_recording_runs_the_same_twice skier::a_held_stick_does_not_turn_the_skis_across_a_jump
```

## Focused runs

```sh
# The crouch and flick that start a jump
cargo test --locked -p firn-sim --lib skier::pop::
env -u CARGO_TARGET_DIR cargo mutants -p firn-sim -f crates/firn-sim/src/skier/pop.rs \
  --cargo-arg=--lib -- skier::pop::

# A gate crossing, split times and the finish
env -u CARGO_TARGET_DIR cargo mutants -p firn-world -f crates/firn-world/src/course/clock.rs \
  --cargo-arg=--lib --cargo-arg=--test=all -- -- course::clock:: course::a_missed_gate

# Which ear hears a close pass
env -u CARGO_TARGET_DIR cargo mutants -p firn-app -f crates/firn-app/src/audio/scene.rs \
  -F encounter --cargo-arg=--lib -- audio::scene::
```

Add `--list --diff` before the first `--` to preview the changes.
Check the list even with a name filter. In cargo-mutants 27.1.0, filtering
`sim.rs` for `replace Sim::step with` also selected nine unrelated field
deletions.

Use `--cargo-arg` to select the same test targets for compilation and execution.
Otherwise Cargo can rebuild unrelated tests and examples for every
mutation. The first `--` passes the rest to `cargo test`. In the clock
example the second `--` passes both name filters to Rust's test harness.

### Back and the uphill warning

Run these tests in a disposable copy. Make one change at a time, check the
failure, then restore the original and check that both tests pass again.

```sh
cargo test --locked -p firn-app --lib -- --exact \
  ui::screens::places::tests::back_returns_to_the_title_without_choosing_a_place \
  ui::screens::hud::uphill_ignores_body_bob_and_almost_level_travel
```

- In `crates/firn-app/src/ui/screens/places.rs`, change the `"Back"` prompt's
  command from `UiCommand::Back` to `UiCommand::None`. The click helper fails
  on `Back` before it applies the command or checks for the title screen.
- In `crates/firn-app/src/ui/screens/hud.rs`, change `degrees > 0` to
  `degrees != 0` in `uphill_degrees`. The downhill case gets `Some(-45)`
  where it expects `None`.

### Reading the results

For shorter rebuilds on these small cases, prefix the mutation command with
`CARGO_PROFILE_TEST_OPT_LEVEL=0 CARGO_PROFILE_TEST_DEBUG=0`. Leave the full
suite on its usual optimised profile.

Check each survivor for a missing case, a test outside the filter, or a
change with no observable effect. For instance, changing which ear receives
a sound at zero volume leaves the stereo output unchanged. Count timeouts
and build failures separately. A result applies only to the selected code
and tests. See the [first comparison](../evidence/index.md#mutation-testing)
for the two changes that survived these checks.

## Checking a complete trip

After changing how the skier moves, also run the Expedition pilot on the
unchanged game and on the new build. This longer test builds a mountain,
skis six descents, and checks retries and the return to the title. It is
skipped by the standard suite.

```sh
cargo test --locked -p firn-app --lib -- --ignored --exact game::expedition::tests::expedition_pilot
```
