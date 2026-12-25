//! Something that gives way to something else in the same place: the old fades out where it
//! stood while the new comes.

use gpui_kit::{App, Div, ElementId, ParentElement as _, SharedString, Styled as _, Window, div};

use crate::motion::{arrive, leave};

#[derive(Debug)]
pub struct Swap<T> {
    now: T,
    before: Option<T>,
    /// How many have been here. It tells one from the next.
    count: u64,
}

impl<T> Swap<T> {
    pub fn new(now: T) -> Self {
        Self {
            now,
            before: None,
            count: 0,
        }
    }

    pub fn now(&self) -> &T {
        &self.now
    }

    /// Changes it where it stands, without movement: for a number that runs.
    pub fn now_mut(&mut self) -> &mut T {
        &mut self.now
    }

    /// As wide as its parent and as high as `draw` makes the one that is here now.
    pub fn show(
        &self,
        name: &'static str,
        draw: impl Fn(&T, &App) -> Div,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let id = |count| ElementId::NamedInteger(SharedString::new_static(name), count);
        let before = self.before.as_ref().and_then(|before| {
            let place = div().absolute().top_0().left_0().w_full();
            let before = place.child(draw(before, cx));
            leave(before, id(self.count - 1), window, cx)
        });
        let now = div().w_full().child(draw(&self.now, cx));
        div()
            .relative()
            .w_full()
            .children(before)
            .child(arrive(now, id(self.count), window, cx))
    }
}

impl<T: PartialEq> Swap<T> {
    /// `next` takes the place, unless it is the same.
    pub fn give_way(&mut self, next: T) {
        if next != self.now {
            self.before = Some(std::mem::replace(&mut self.now, next));
            self.count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_something_else_takes_the_place() {
        let mut words = Swap::new("one");
        words.give_way("one");
        assert_eq!((words.count, words.before), (0, None));
        words.give_way("two");
        assert_eq!(
            (words.count, words.before, words.now),
            (1, Some("one"), "two")
        );
    }
}
