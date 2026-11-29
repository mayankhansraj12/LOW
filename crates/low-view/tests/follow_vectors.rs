//! The follow and jump-pill vectors (`tests/fixtures/ui/follow.json`, plan-frontier 4.2)
//! agree with a reference model of their own rules, and with the `[limits]` tokens. Both
//! apps' follow state machines replay the same file (`Follow` in the egui transcript,
//! `FollowState` on the Mac).

use low_view::tokens::Tokens;
use serde_json::Value;

fn vectors() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/ui/follow.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The rules as `follow.json`'s `model` lines say them, in points.
struct Reference {
    threshold: f64,
    pill_distance: f64,
    pill_view_frac: f64,
    view: f64,
    content: f64,
    offset: f64,
    following: bool,
    pill: bool,
    /// Content arrived since following paused.
    arrived: f64,
    /// A pending card waits below, not fully in view.
    waiting: bool,
    gliding: bool,
}

impl Reference {
    fn below_view(&self) -> f64 {
        self.content - self.offset - self.view
    }

    fn max_offset(&self) -> f64 {
        (self.content - self.view).max(0.0)
    }

    fn pill_rule(&mut self) {
        if self.gliding {
            self.pill = false;
            return;
        }
        let d = self.below_view();
        let far = d > self.pill_distance.max(self.pill_view_frac * self.view);
        let a_view_arrived = !self.following && self.arrived > self.view;
        self.pill = (self.pill && d > self.threshold) || far || self.waiting || a_view_arrived;
    }

    fn apply(&mut self, event: &Value) {
        let (kind, v) = event.as_object().unwrap().iter().next().unwrap();
        let n = v.as_f64().unwrap_or(0.0);
        match kind.as_str() {
            "grow" => {
                self.content += n;
                if self.following && !self.gliding {
                    self.offset = self.max_offset();
                } else if !self.following {
                    self.arrived += n;
                }
            }
            "scroll" => {
                self.offset = (self.offset + n).clamp(0.0, self.max_offset());
                if n < 0.0 {
                    if self.following {
                        self.arrived = 0.0;
                    }
                    self.following = false;
                } else if n > 0.0 && self.below_view() <= self.threshold {
                    self.following = true;
                    self.arrived = 0.0;
                }
            }
            "bounce" => {}
            "pending" => {
                self.waiting = v["below"].as_bool().unwrap() && !v["in_view"].as_bool().unwrap();
            }
            "jump" => {
                self.following = true;
                self.arrived = 0.0;
                self.gliding = true;
            }
            "glide" => self.offset = (self.offset + n).clamp(0.0, self.max_offset()),
            "glide_end" => {
                self.gliding = false;
                self.offset = self.max_offset();
            }
            other => panic!("unknown event `{other}`"),
        }
        self.pill_rule();
    }

    fn check(&self, want: &Value, at: &str) {
        assert_eq!(
            want["following"].as_bool(),
            Some(self.following),
            "{at}: following"
        );
        assert_eq!(want["pill"].as_bool(), Some(self.pill), "{at}: pill");
        assert_eq!(
            want["from_end"].as_f64(),
            Some(self.below_view()),
            "{at}: from_end"
        );
    }
}

#[test]
fn the_limits_are_the_tokens() {
    let v = vectors();
    let limits = &Tokens::get().limits;
    assert_eq!(
        v["follow_threshold"].as_f64(),
        Some(limits.follow_threshold as f64)
    );
    assert_eq!(
        v["pill_distance"].as_f64(),
        Some(limits.pill_distance as f64)
    );
    let frac = v["pill_view_frac"].as_f64().unwrap();
    assert!((frac - limits.pill_view_frac as f64).abs() < 1e-6);
}

#[test]
fn every_step_follows_the_rules() {
    let v = vectors();
    let cases = v["cases"].as_array().unwrap();
    assert!(cases.len() >= 10, "the cases of plan 4.2");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let view = case["view"].as_f64().unwrap();
        let content = case["content"].as_f64().unwrap();
        let offset = case["offset"].as_f64().unwrap_or((content - view).max(0.0));
        let threshold = v["follow_threshold"].as_f64().unwrap();
        let mut r = Reference {
            threshold,
            pill_distance: v["pill_distance"].as_f64().unwrap(),
            pill_view_frac: v["pill_view_frac"].as_f64().unwrap(),
            view,
            content,
            offset,
            following: content - offset - view <= threshold,
            pill: false,
            arrived: 0.0,
            waiting: false,
            gliding: false,
        };
        r.pill_rule();
        r.check(&case["start"], &format!("{name} start"));
        for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            r.apply(&step["event"]);
            r.check(step, &format!("{name} step {i}"));
        }
    }
}

#[test]
fn every_rule_is_exercised() {
    let v = vectors();
    let mut kinds = std::collections::BTreeSet::new();
    let (mut paused, mut pill, mut sticky) = (false, false, false);
    for case in v["cases"].as_array().unwrap() {
        let mut was_pill = case["start"]["pill"].as_bool().unwrap();
        for step in case["steps"].as_array().unwrap() {
            kinds.insert(
                step["event"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .next()
                    .unwrap()
                    .clone(),
            );
            paused |= !step["following"].as_bool().unwrap();
            let now = step["pill"].as_bool().unwrap();
            pill |= now;
            // Shown, and kept although the end is nearer than the pill's distance.
            sticky |= was_pill && now && step["from_end"].as_f64().unwrap() < 240.0;
            was_pill = now;
        }
    }
    let all = [
        "bounce",
        "glide",
        "glide_end",
        "grow",
        "jump",
        "pending",
        "scroll",
    ];
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), all);
    assert!(paused && pill && sticky);
}
