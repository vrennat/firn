//! Outfits are made beside the game, one at a time, by a tailor who can be sent away.
//! One who takes too long, or breaks down over an outfit, is replaced, and that outfit is
//! tried once more. After that it is given up for a while and never holds up another. If
//! no tailor comes at all, no outfit is to blame, and all of them wait.

use super::{Detail, Order, Shape};

/// A thread, or a Web Worker in the browser.
pub(super) trait Tailor {
    type Made;
    /// Hands over an order, which counts instead of the one before.
    fn begin(&mut self, order: Order);
    /// How far the last order is.
    fn news(&mut self) -> News<Self::Made>;
    /// Sends this one away, whatever keeps it busy. The next order goes to another.
    fn dismiss(&mut self);
    /// Whether the others would still get their clothes if one more never let go of an outfit.
    fn spare(&self) -> bool {
        true
    }
}

pub(super) enum News<M> {
    /// Nobody works here, or nobody could come.
    Nobody,
    /// The tailor is on the way and has taken nothing up yet. In a browser the worker
    /// loads the game first.
    Expected,
    /// The order before is still in hand.
    Later,
    InHand,
    /// Made and on its way, which takes a page some frames.
    #[cfg(target_arch = "wasm32")]
    Sent,
    Made(M),
    /// Broken down over this order, or else over the one before.
    Broken {
        this: bool,
    },
}

/// Time for one outfit, s. It takes a tenth of a second.
const PATIENCE: f64 = 10.;
/// Time for a tailor to come, s. In a browser there is something to load on the way.
const JOURNEY: f64 = 30.;
/// Until somebody looks for a tailor again when none came, s.
const PAUSE: f64 = 3.;
/// Until an outfit that failed twice gets another chance, s. Each time twice as long.
const AGAIN: f64 = 60.;

/// An order, and whether somebody wears the same outfit already, made for another distance.
type Errand = (Order, bool);

struct Out {
    last: Errand,
    /// What the tailor works on. A new order waits until the piece in hand is done.
    hand: Errand,
    /// Since when, or since when the tailor is on the way.
    since: f64,
    here: bool,
}

struct Failed {
    shape: Shape,
    /// The only level that fails, or none if they all do.
    detail: Option<Detail>,
    times: u32,
    /// Until when it is not tried again.
    until: f64,
    /// Whether a tailor never let go of it. Where nobody can stop one, only so many are
    /// risked for it.
    held: bool,
    told: bool,
}

pub(super) struct Orders<T> {
    pub tailor: T,
    out: Option<Out>,
    failed: Vec<Failed>,
    /// No tailor came: when to look for one again.
    pause: Option<f64>,
}

impl<T: Tailor> Orders<T> {
    pub fn new(tailor: T) -> Self {
        Self {
            tailor,
            out: None,
            failed: vec![],
            pause: None,
        }
    }

    fn given_up(&self, failed: &Failed, now: f64) -> bool {
        failed.times > 1 && now < failed.until || failed.held && !self.tailor.spare()
    }

    /// What can be had of an outfit: this level, or the nearest one if this one fails, or
    /// none if the outfit is given up.
    pub fn possible(&self, order: Order, now: f64) -> Option<Order> {
        let fails = |detail: &Detail| {
            self.failed.iter().any(|f| {
                f.shape == order.shape
                    && f.detail.is_none_or(|d| d == *detail)
                    && self.given_up(f, now)
            })
        };
        let away = |detail: &Detail| (*detail as usize).abs_diff(order.detail as usize);
        let detail = (Detail::ALL.into_iter())
            .filter(|d| !fails(d))
            .min_by_key(away)?;
        Some(Order { detail, ..order })
    }

    /// Somebody chose this outfit anew, so it gets two more tries.
    pub fn forgive(&mut self, shape: Shape) {
        for failed in &mut self.failed {
            if failed.shape == shape {
                failed.times = 0;
            }
        }
    }

    /// The outfit, once it is there. Call it in every frame that needs one, with what is
    /// [`possible`](Self::possible). If the same outfit is being made for another distance,
    /// that comes first: it can be worn as well, and a camera that goes back and forth would
    /// begin again and again. `worn` is for one that is on already, at another level.
    pub fn ask(&mut self, order: Order, worn: bool, now: f64) -> Option<(Order, T::Made)> {
        let made = self.hear(now);
        if made.as_ref().is_some_and(|(o, _)| o.shape == order.shape) {
            return made;
        }
        let same = |out: &Out| out.last.0.shape == order.shape;
        if !self.out.as_ref().is_some_and(same)
            && self.pause.is_none_or(|until| now >= until)
            && self.possible(order, now) == Some(order)
        {
            let last = (order, worn);
            if let Some(out) = &mut self.out {
                out.last = last;
            } else {
                self.out = Some(Out {
                    last,
                    hand: last,
                    since: now,
                    here: false,
                });
            }
            self.tailor.begin(order);
        }
        None
    }

    fn hear(&mut self, now: f64) -> Option<(Order, T::Made)> {
        let out = self.out.as_mut()?;
        let news = self.tailor.news();
        if !out.here && !matches!(news, News::Expected | News::Nobody) {
            (out.here, out.since) = (true, now);
            self.pause = None;
        }
        let waited = now - out.since;
        let (why, guilty) = match news {
            News::Made(mesh) => {
                let Order { shape, detail } = out.last.0;
                self.out = None;
                self.failed
                    .retain(|f| f.shape != shape || f.detail.is_some_and(|d| d != detail));
                return Some((Order { shape, detail }, mesh));
            }
            News::InHand if out.hand != out.last => {
                (out.hand, out.since) = (out.last, now);
                return None;
            }
            News::Broken { this } => ("broken", Some(if this { out.last } else { out.hand })),
            News::InHand | News::Later if waited > PATIENCE => ("late", Some(out.hand)),
            News::Expected if waited > JOURNEY => ("late", None),
            News::Nobody => ("nobody", None),
            _ => return None,
        };
        self.out = None;
        self.tailor.dismiss();
        if let Some(errand) = guilty {
            self.blame(errand, why, now);
        } else if self.pause.replace(now + PAUSE).is_none() {
            super::worker::note(&format!("why={why} tailor=none"));
        }
        None
    }

    fn blame(&mut self, (order, worn): Errand, why: &str, now: f64) {
        let Order { shape, detail } = order;
        let known = |f: &Failed| f.shape == shape && f.detail.is_none_or(|d| d == detail);
        let i = self.failed.iter().position(known).unwrap_or_else(|| {
            self.failed.push(Failed {
                shape,
                detail: worn.then_some(detail),
                times: 0,
                until: 0.,
                held: false,
                told: false,
            });
            self.failed.len() - 1
        });
        let failed = &mut self.failed[i];
        failed.times += 1;
        failed.held |= why == "late";
        failed.until = now + AGAIN * f64::from(1 << (failed.times.max(2) - 2).min(6));
        if self.given_up(&self.failed[i], now) && !self.failed[i].told {
            self.failed[i].told = true;
            let (skis, code) = (shape.skis, shape.look().code());
            super::worker::note(&format!(
                "why={why} detail={detail:?} skis={skis:?} look={code}"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Look, SkiPreset};
    use super::*;

    /// Says what the test wants.
    struct Dummy {
        says: fn() -> News<()>,
        spare: bool,
        begun: Vec<Order>,
        sent_away: usize,
    }

    impl Tailor for Dummy {
        type Made = ();
        fn begin(&mut self, order: Order) {
            self.begun.push(order);
        }
        fn news(&mut self) -> News<()> {
            (self.says)()
        }
        fn dismiss(&mut self) {
            self.sent_away += 1;
        }
        fn spare(&self) -> bool {
            self.spare
        }
    }

    const BROKEN: fn() -> News<()> = || News::Broken { this: true };

    fn orders(says: fn() -> News<()>) -> Orders<Dummy> {
        Orders::new(Dummy {
            says,
            spare: true,
            begun: vec![],
            sent_away: 0,
        })
    }

    fn tall(height: u8) -> Order {
        let mut look = Look::default();
        look.body.height = height;
        Order {
            shape: Shape::new(&look, SkiPreset::default()),
            detail: Detail::Close,
        }
    }

    /// Whoever keeps choosing gets the last choice as soon as the time of the outfit that
    /// holds the tailor is over, and only that one is to blame.
    #[test]
    fn choosing_on_gives_a_stuck_tailor_no_more_time() {
        let mut o = orders(|| News::InHand);
        o.ask(tall(0), false, 0.);
        o.ask(tall(0), false, 0.1);
        o.tailor.says = || News::Later;
        for i in 1..=4 {
            o.ask(tall(i), false, f64::from(i) * 2.);
        }
        assert_eq!(o.tailor.sent_away, 0);
        o.ask(tall(5), false, 10.2);
        assert_eq!(o.tailor.sent_away, 1);
        assert_eq!(o.tailor.begun.last(), Some(&tall(5)));
        o.tailor.says = || News::Made(());
        assert_eq!(o.ask(tall(5), false, 10.3), Some((tall(5), ())));
        // One more failure is the last for that one. The others have none so far.
        o.tailor.says = BROKEN;
        for height in [0, 1, 2, 3, 4, 5] {
            o.ask(tall(height), false, 11.);
            o.ask(tall(height), false, 11.);
            assert_eq!(o.possible(tall(height), 11.).is_none(), height == 0);
        }
    }

    #[test]
    fn the_way_to_the_shop_is_no_time_for_an_outfit() {
        let mut o = orders(|| News::Expected);
        o.ask(tall(0), false, 0.);
        o.ask(tall(0), false, 25.);
        o.ask(tall(1), false, 29.);
        o.tailor.says = || News::Later;
        o.ask(tall(1), false, 29.5);
        o.tailor.says = || News::InHand;
        o.ask(tall(1), false, 30.);
        o.ask(tall(1), false, 39.9);
        assert_eq!(o.tailor.sent_away, 0);
        o.ask(tall(1), false, 40.1);
        assert_eq!(o.tailor.sent_away, 1);
    }

    /// Neither a page without a line nor a machine without a free thread takes an outfit
    /// off the list, and nobody looks for a tailor in every frame.
    #[test]
    fn without_a_tailor_all_outfits_wait() {
        let mut o = orders(|| News::Nobody);
        for i in 0..6000 {
            assert_eq!(o.ask(tall(0), false, f64::from(i) / 60.), None);
        }
        assert!((30..=34).contains(&o.tailor.begun.len()));
        o.tailor.says = || News::Expected;
        for i in 0..6000 {
            o.ask(tall(0), false, 100. + f64::from(i) / 60.);
        }
        assert!((33..=38).contains(&o.tailor.begun.len()));
        assert_eq!(o.possible(tall(0), 200.), Some(tall(0)));
        o.tailor.says = || News::Made(());
        assert!((0..200).any(|i| o.ask(tall(0), false, 200. + f64::from(i) / 60.).is_some()));
    }

    #[test]
    fn who_was_given_up_gets_another_chance() {
        let mut o = orders(BROKEN);
        let tries = |o: &mut Orders<Dummy>, now: f64| {
            let before = o.tailor.begun.len();
            for _ in 0..50 {
                if o.possible(tall(0), now).is_some() {
                    o.ask(tall(0), false, now);
                }
            }
            o.tailor.begun.len() - before
        };
        assert_eq!(tries(&mut o, 0.), 2);
        assert_eq!(tries(&mut o, 59.), 0);
        assert_eq!(tries(&mut o, 61.), 1);
        assert_eq!(tries(&mut o, 180.), 0);
        assert_eq!(tries(&mut o, 182.), 1);
        o.forgive(tall(0).shape);
        assert_eq!(tries(&mut o, 183.), 2);
        // Good at last: all is forgotten.
        o.forgive(tall(0).shape);
        o.ask(tall(0), false, 184.);
        o.tailor.says = || News::Made(());
        assert!(o.ask(tall(0), false, 184.).is_some());
        o.tailor.says = BROKEN;
        assert_eq!(tries(&mut o, 185.), 2);
    }

    #[test]
    fn one_level_that_fails_leaves_the_others() {
        let near = Order {
            detail: Detail::Near,
            ..tall(0)
        };
        for worn in [true, false] {
            let mut o = orders(BROKEN);
            for _ in 0..3 {
                o.ask(tall(0), worn, 0.);
            }
            assert_eq!(o.possible(tall(0), 0.), worn.then_some(near));
            assert_eq!(o.possible(near, 0.), worn.then_some(near));
        }
    }

    /// Where a tailor who is stuck cannot be stopped, the last ones are kept for others.
    #[test]
    fn who_holds_a_tailor_gets_no_other_when_they_run_short() {
        for (says, late, asked) in [
            (BROKEN, false, &[0., 0.1][..]),
            (|| News::InHand, true, &[0., 0.1, 11.]),
        ] {
            let mut o = orders(says);
            o.tailor.spare = false;
            for now in asked {
                o.ask(tall(0), false, *now);
            }
            assert_eq!(o.possible(tall(0), 11.).is_none(), late);
            o.forgive(tall(0).shape);
            assert_eq!(o.possible(tall(0), 11.).is_none(), late);
            o.tailor.spare = true;
            assert_eq!(o.possible(tall(0), 11.), Some(tall(0)));
        }
    }
}
