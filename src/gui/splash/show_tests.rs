use super::super::canvas::H;
use super::*;

const STAGE: Stage = Stage {
    w: 480,
    window_half: (125.0, 90.0),
    prompt: "CLICK ANYWHERE TO CONTINUE",
};
const FRAME: f64 = 0.02;

/// A show with somebody attending it.
struct Rehearsal {
    show: Show,
    cue: Cue,
}

impl Rehearsal {
    fn new() -> Self {
        Self {
            show: Show::new(STAGE, true, 7),
            cue: Cue {
                now: 5.0,
                is_dark: true,
                focused: true,
                pointer: None,
                clicked: false,
                dismissed: false,
                active: true,
                interface_painted: false,
            },
        }
    }

    fn step(&mut self) -> Act {
        self.cue.now += FRAME;
        let act = self.show.frame(&self.cue);
        self.cue.clicked = false;
        self.cue.dismissed = false;
        act
    }

    /// Plays until something else than `act` happens and returns that with the time
    /// it took.
    fn play_through(&mut self, act: Act) -> (Act, f64) {
        let start = self.cue.now;
        loop {
            let next = self.step();
            if next != act {
                return (next, self.cue.now - start);
            }
            assert!(self.cue.now - start < 60.0, "stuck in {act:?}");
        }
    }

    fn play_for(&mut self, seconds: f64) -> Act {
        let until = self.cue.now + seconds;
        let mut act = self.step();
        while self.cue.now < until {
            act = self.step();
        }
        act
    }
}

#[test]
fn a_dismissal_during_the_intro_is_kept_until_the_title_stands() {
    let mut r = Rehearsal::new();
    r.play_for(0.1);
    r.cue.dismissed = true;
    let (act, waited) = r.play_through(Act::Playing);
    assert_eq!(act, Act::AwaitingInterface);
    assert!((0.7..0.8).contains(&waited), "{waited}");
}

#[test]
fn the_scene_parts_only_after_the_interface_beneath_was_painted() {
    let mut r = Rehearsal::new();
    r.play_for(2.0);
    r.cue.clicked = true;
    r.cue.pointer = Some((5, 5));
    assert_eq!(r.step(), Act::AwaitingInterface);
    assert_eq!(r.play_for(0.2), Act::AwaitingInterface);
    r.cue.interface_painted = true;
    let closing = Act::Parting {
        window_hidden: false,
        pointer_released: false,
    };
    assert_eq!(r.step(), closing);
    let (hidden, closing_time) = r.play_through(closing);
    let covered = Act::Parting {
        window_hidden: true,
        pointer_released: false,
    };
    assert_eq!(hidden, covered);
    assert!(closing_time < f64::from(T_VEIL_DELAY) + FRAME);
    let (released, _) = r.play_through(covered);
    let open = Act::Parting {
        window_hidden: true,
        pointer_released: true,
    };
    assert_eq!(released, open);
    // What lies beneath gets the pointer once it can be seen.
    let clear = r.show.pixels().iter().filter(|p| p.a() < 128).count();
    assert!(clear > STAGE.w * H * 9 / 10, "only {clear} clear");
    assert_eq!(r.play_through(open).0, Act::Over);
}

#[test]
fn an_interface_that_never_reports_cannot_hold_the_scene_up() {
    let mut r = Rehearsal::new();
    r.play_for(2.0);
    r.cue.dismissed = true;
    r.step();
    let (act, waited) = r.play_through(Act::AwaitingInterface);
    assert!(matches!(act, Act::Parting { .. }));
    assert!((waited - INTERFACE_WAIT).abs() < 2.0 * FRAME, "{waited}");
}

#[test]
fn the_mood_button_asks_for_the_other_theme_and_does_not_dismiss() {
    let mut r = Rehearsal::new();
    let on_chip = (0..STAGE.w as i32 * H as i32)
        .map(|i| (i % STAGE.w as i32, i / STAGE.w as i32))
        .find(|&(x, y)| hud::chip_contains(STAGE.w, x, y))
        .expect("the button is on the stage");
    r.play_for(2.0);
    r.cue.pointer = Some(on_chip);
    r.cue.clicked = true;
    assert_eq!(r.step(), Act::Playing);
    assert!(r.show.chip_hovered());
    assert!(r.show.take_mood_request() && !r.show.take_mood_request());
    r.cue.is_dark = false;
    assert_eq!(r.play_for(1.0), Act::Playing);
}

#[test]
fn a_splash_left_behind_other_windows_leaves_in_silence() {
    let mut r = Rehearsal::new();
    r.play_for(2.0);
    r.cue.focused = false;
    r.play_for(AUTO_EXIT_DELAY - 0.5);
    // Coming back in time starts the wait over.
    r.cue.focused = true;
    r.step();
    r.cue.focused = false;
    let (act, waited) = r.play_through(Act::Playing);
    assert_eq!(act, Act::AwaitingInterface);
    assert!((waited - AUTO_EXIT_DELAY).abs() < 3.0 * FRAME, "{waited}");
    assert!(r.show.quiet);

    let mut dismissed = Rehearsal::new();
    dismissed.play_for(2.0);
    dismissed.cue.dismissed = true;
    dismissed.step();
    assert!(!dismissed.show.quiet);
}

#[test]
fn an_untouched_splash_leaves_only_after_the_unattended_delay() {
    const { assert!(UNATTENDED_EXIT_DELAY > AUTO_EXIT_DELAY) };
    let mut last = None;
    assert!(!unattended_exit_due(false, 5.0, &mut last));
    let deadline = 5.0 + UNATTENDED_EXIT_DELAY;
    assert!(!unattended_exit_due(false, deadline - 0.1, &mut last));
    assert!(unattended_exit_due(false, deadline, &mut last));
    assert!(!unattended_exit_due(true, deadline + 1.0, &mut last));
    let later = deadline + 1.0 + UNATTENDED_EXIT_DELAY;
    assert!(!unattended_exit_due(false, later - 0.1, &mut last));
}

#[test]
fn a_stall_stretches_the_show_instead_of_skipping_it() {
    let mut last = None;
    assert_eq!(advance_clock(2.6, &mut last), 0.0);
    assert!((f64::from(advance_clock(3.2, &mut last)) - MAX_FRAME_DT).abs() < 1e-6);
    assert!((advance_clock(3.21, &mut last) - 0.01).abs() < 1e-6);
}
