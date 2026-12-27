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
cargo mutants -j 1 --jobserver-tasks=2 -p firn-sim \
  -f crates/firn-sim/src/skier/pop.rs -F 'Pop::begun' -- --lib skier::pop::
```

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

## Focused runs

```sh
# The crouch and flick that start a jump
cargo test --locked -p firn-sim --lib skier::pop::
cargo mutants -p firn-sim -f crates/firn-sim/src/skier/pop.rs -- --lib skier::pop::

# A gate crossing, split times and the finish
cargo mutants -p firn-world -f crates/firn-world/src/course/clock.rs \
  -- --lib --test all -- course::clock:: course::a_missed_gate

# Which ear hears a close pass
cargo mutants -p firn-app -f crates/firn-app/src/audio/scene.rs -F encounter \
  -- --lib audio::scene::
```

Add `--list --diff` before the first `--` to preview the changes. The options
before that delimiter select code to mutate. The rest select tests to run.

Some mistakes are easier to try by hand. In a disposable copy, make the
`BACK` button in `crates/firn-app/src/ui/screens/places.rs` return
`UiCommand::None`. Run `cargo test --locked -p firn-app --lib ui::screens::`.
The click should leave the test on `Places` when it expects `Title`. Restore
`UiCommand::Back` and check that the test passes.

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
