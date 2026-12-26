//! Which of the controls that look alike had their pass already. In doubt one
//! had it: leaving one out can be made good, a second pass may undo the first.

use crate::eyes_shared::One;

#[derive(Default)]
pub struct Ledger {
    /// Whether this program names a control the same way each time. Not known
    /// before the first one is in view.
    keeps_marks: Option<bool>,
    done: Vec<Done>,
    /// Those that waited for their turn when the latest pass began. Nothing
    /// once the list was scrolled: they may be out of view.
    waiting: Option<Vec<One>>,
}

struct Done {
    one: One,
    /// Nothing else in view had the same name and entry.
    was_unique: bool,
    /// The program made its list anew, and with it every mark.
    by_label: bool,
}

impl Done {
    /// An entry that had its name to itself is the same one when it comes back,
    /// even if its program made it anew while it was out of view.
    fn is_known_by_label(&self) -> bool {
        self.by_label || (self.was_unique && self.one.owner.is_some())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    Next(Vec<One>),
    NoneLeft,
    /// The list is new, and its entries do not tell which were done.
    Unclear,
}

impl Ledger {
    /// `keeps_marks` is only asked once there is something to ask about.
    pub fn meet(&mut self, now: &[One], keeps_marks: impl FnOnce() -> bool) {
        if self.keeps_marks.is_none() && !now.is_empty() {
            self.keeps_marks = Some(keeps_marks());
        }
    }

    /// Whose turn it is among those in view now: the first that can be reached.
    pub fn turn(&mut self, now: &[One]) -> Turn {
        let is_new_list = self
            .waiting
            .as_ref()
            .is_some_and(|waiting| !waiting.iter().any(|it| now.iter().any(|one| one.is(it))));
        if is_new_list {
            for done in &mut self.done {
                done.by_label = true;
            }
        }
        let is_unclear = |one: &One| {
            let like_it = |done: &&Done| done.by_label && done.one.is_called_like(one);
            self.done
                .iter()
                .find(like_it)
                .is_some_and(|it| !it.was_unique)
        };
        if now.iter().any(is_unclear) {
            return Turn::Unclear;
        }
        let left: Vec<One> = now.iter().filter(|one| !self.had(one)).cloned().collect();
        if left.is_empty() {
            Turn::NoneLeft
        } else {
            Turn::Next(left)
        }
    }

    /// Whether any of those that wait is there, or none was left to wait for.
    pub fn is_back(&self, now: &[One]) -> bool {
        self.waiting.as_ref().is_none_or(|waiting| {
            waiting.is_empty()
                || waiting
                    .iter()
                    .any(|it| now.iter().any(|one| one.is(it) || one.is_called_like(it)))
        })
    }

    fn had(&self, one: &One) -> bool {
        self.done.iter().any(|done| {
            done.one.is(one) || (done.is_known_by_label() && done.one.is_called_like(one))
        })
    }

    /// `one` gets its pass now.
    pub fn begin(&mut self, one: &One, now: &[One]) {
        self.waiting = Some(
            now.iter()
                .filter(|other| !other.is(one) && !self.had(other))
                .cloned()
                .collect(),
        );
        let namesakes = now.iter().filter(|other| other.is_called_like(one));
        self.done.push(Done {
            one: one.clone(),
            was_unique: namesakes.count() < 2,
            by_label: self.keeps_marks == Some(false),
        });
    }

    pub fn scrolled(&mut self) {
        self.waiting = None;
    }

    pub fn latest(&self) -> Option<&One> {
        self.done.last().map(|done| &done.one)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(entries: &[(&str, &str)]) -> Vec<One> {
        entries
            .iter()
            .map(|(owner, mark)| One::sample("Drop", Some(owner), Some(mark)))
            .collect()
    }

    fn next(ledger: &mut Ledger, now: &[One]) -> Option<String> {
        match ledger.turn(now) {
            Turn::Next(left) => {
                ledger.begin(&left[0], now);
                left[0].owner.clone()
            }
            _ => None,
        }
    }

    #[test]
    fn entries_that_go_or_stay_each_get_one_pass() {
        let mut goes = Ledger::default();
        assert_eq!(
            next(&mut goes, &list(&[("a", "1"), ("b", "2")])).unwrap(),
            "a"
        );
        assert_eq!(next(&mut goes, &list(&[("b", "2")])).unwrap(), "b");
        assert_eq!(goes.turn(&[]), Turn::NoneLeft);

        let mut stays = Ledger::default();
        let all = list(&[("a", "1"), ("b", "2")]);
        assert_eq!(next(&mut stays, &all).unwrap(), "a");
        assert_eq!(next(&mut stays, &all).unwrap(), "b");
        assert_eq!(stays.turn(&all), Turn::NoneLeft);
    }

    #[test]
    fn a_page_that_was_left_and_opened_again_goes_on_where_it_was() {
        let mut ledger = Ledger::default();
        next(&mut ledger, &list(&[("a", "1"), ("b", "2"), ("c", "3")]));
        assert!(!ledger.is_back(&[]) && !ledger.is_back(&list(&[("a", "11")])));
        let again = list(&[("a", "11"), ("b", "12"), ("c", "13")]);
        assert!(ledger.is_back(&again));
        assert_eq!(next(&mut ledger, &again).unwrap(), "b");
    }

    #[test]
    fn equal_entries_are_told_apart_only_while_their_list_lives() {
        let mut ledger = Ledger::default();
        next(&mut ledger, &list(&[("x", "1"), ("x", "2"), ("x", "3")]));
        assert!(next(&mut ledger, &list(&[("x", "2"), ("x", "3")])).is_some());
        assert_eq!(
            ledger.turn(&list(&[("x", "21"), ("x", "23")])),
            Turn::Unclear
        );
    }

    #[test]
    fn new_entries_after_scrolling_do_not_make_a_new_list() {
        let mut ledger = Ledger::default();
        next(&mut ledger, &list(&[("x", "1"), ("x", "2")]));
        next(&mut ledger, &list(&[("x", "1"), ("x", "2")]));
        ledger.scrolled();
        assert!(next(&mut ledger, &list(&[("x", "3"), ("x", "4")])).is_some());
    }

    #[test]
    fn a_program_with_new_marks_each_time_never_gets_a_second_pass() {
        let mut ledger = Ledger::default();
        ledger.meet(&[], || panic!("nothing is in view yet"));
        ledger.meet(&list(&[("a", "1"), ("b", "2")]), || false);
        assert_eq!(
            next(&mut ledger, &list(&[("a", "3"), ("b", "4")])).unwrap(),
            "a"
        );
        ledger.scrolled();
        assert_eq!(
            next(&mut ledger, &list(&[("a", "5"), ("b", "6")])).unwrap(),
            "b"
        );
        ledger.scrolled();
        assert_eq!(
            ledger.turn(&list(&[("a", "7"), ("b", "8")])),
            Turn::NoneLeft
        );

        let mut equal = Ledger::default();
        equal.meet(&list(&[("x", "1"), ("x", "2")]), || false);
        next(&mut equal, &list(&[("x", "1"), ("x", "2")]));
        assert_eq!(equal.turn(&list(&[("x", "3"), ("x", "4")])), Turn::Unclear);
    }

    #[test]
    fn an_entry_that_was_made_anew_out_of_view_is_still_the_same() {
        let mut ledger = Ledger::default();
        next(&mut ledger, &list(&[("a", "1"), ("b", "2")]));
        ledger.scrolled();
        assert_eq!(
            next(&mut ledger, &list(&[("a", "9"), ("b", "2")])).unwrap(),
            "b"
        );
    }
}
