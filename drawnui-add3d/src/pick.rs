//! What a 3D control's surfaces answer under the pointer: taps for the app (`on_tapped_3d`) and the
//! press, drag and release that slots read as `iMouse`. Where a movement slot moves the surfaces and
//! the control draws on a GPU, the GPU picks them where it drew them, one at a time, read back
//! without waiting (`render::take_picks`); elsewhere the CPU ray answers at once. Answers are kept in
//! the order asked, so a release never comes before the press it ends.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use super::render::{self, PickOutcome, PickRequest, Picked};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PickKind {
    /// A tap, for `on_tapped_3d`.
    Tap,
    /// The pointer went down: `iMouse` xy and zw there.
    Press,
    /// The pointer moved while down: `iMouse` xy there.
    Move,
    /// The pointer went up: `iMouse` zw back to 0 (no position).
    Release,
}

impl PickKind {
    fn from_tag(tag: u32) -> PickKind {
        [
            PickKind::Tap,
            PickKind::Press,
            PickKind::Move,
            PickKind::Release,
        ][tag.min(3) as usize]
    }
}

/// Picks of one control, `T` its hit (`ModelHit`, the layer's object and hit).
pub(super) struct Picker<T> {
    /// Waiting for the GPU: kind and place as a share of the control's width and height.
    queue: RefCell<VecDeque<(PickKind, f32, f32)>>,
    /// Taken by the GPU, not answered yet.
    in_flight: Cell<u32>,
    /// Answered, in order, for the control's next tick.
    done: RefCell<Vec<(PickKind, Option<T>)>>,
}

impl<T> Default for Picker<T> {
    fn default() -> Self {
        Self {
            queue: RefCell::new(VecDeque::new()),
            in_flight: Cell::new(0),
            done: RefCell::new(Vec::new()),
        }
    }
}

impl<T> Picker<T> {
    /// Something asked is not handed to the control yet: it wants frames.
    pub(super) fn busy(&self) -> bool {
        !self.queue.borrow().is_empty()
            || self.in_flight.get() > 0
            || !self.done.borrow().is_empty()
    }

    /// Asked of the GPU (after the next frame). A move replaces a move still waiting.
    pub(super) fn ask(&self, kind: PickKind, fx: f32, fy: f32) {
        let mut queue = self.queue.borrow_mut();
        if kind == PickKind::Move
            && let Some(last) = queue.back_mut()
            && last.0 == PickKind::Move
        {
            *last = (kind, fx, fy);
            return;
        }
        queue.push_back((kind, fx, fy));
    }

    /// Answered now (the CPU ray), after whatever is still waiting.
    pub(super) fn answer(&self, kind: PickKind, hit: Option<T>, fx: f32, fy: f32) {
        if self.queue.borrow().is_empty() && self.in_flight.get() == 0 {
            self.done.borrow_mut().push((kind, hit));
        } else {
            // Behind GPU picks: in turn, answered by the CPU then (`after_draw`).
            self.queue.borrow_mut().push_back((kind, fx, fy));
        }
    }

    /// Before a draw: the pick for the GPU, at `size` pixels. A release at the front is answered
    /// here once nothing before it is still in flight.
    pub(super) fn next(&self, size: (f32, f32)) -> Option<PickRequest> {
        let mut queue = self.queue.borrow_mut();
        while queue.front().is_some_and(|q| q.0 == PickKind::Release) && self.in_flight.get() == 0 {
            queue.pop_front();
            self.done.borrow_mut().push((PickKind::Release, None));
        }
        queue
            .front()
            .filter(|q| q.0 != PickKind::Release)
            .map(|&(kind, fx, fy)| PickRequest {
                x: fx * size.0,
                y: fy * size.1,
                tag: kind as u32,
            })
    }

    /// After the draw: what the GPU took (`asked`: `next` gave a pick) and what it answered;
    /// `found` makes the control's hit of a GPU pick, `cpu` answers at a share of the size.
    pub(super) fn after_draw(
        &self,
        asked: bool,
        size: (f32, f32),
        found: impl Fn(&Picked) -> Option<T>,
        cpu: impl Fn(f32, f32) -> Option<T>,
    ) {
        let report = render::take_picks();
        if asked {
            match report.taken {
                Some(true) => {
                    self.queue.borrow_mut().pop_front();
                    self.in_flight.set(self.in_flight.get() + 1);
                }
                Some(false) => {}
                // This GPU does not pick: the CPU answers everything waiting.
                None => {
                    let waiting: Vec<_> = self.queue.borrow_mut().drain(..).collect();
                    for (kind, fx, fy) in waiting {
                        let hit = if kind == PickKind::Release {
                            None
                        } else {
                            cpu(fx, fy)
                        };
                        self.done.borrow_mut().push((kind, hit));
                    }
                }
            }
        }
        for (request, outcome) in report.answered {
            self.in_flight.set(self.in_flight.get().saturating_sub(1));
            let hit = match outcome {
                PickOutcome::Found(picked) => picked.as_ref().and_then(&found),
                PickOutcome::Cpu => cpu(request.x / size.0, request.y / size.1),
            };
            self.done
                .borrow_mut()
                .push((PickKind::from_tag(request.tag), hit));
        }
    }

    /// The answers since the last call, in order.
    pub(super) fn take(&self) -> Vec<(PickKind, Option<T>)> {
        self.done.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backend_without_gpu_picks_answers_everything_waiting_on_the_cpu_in_order() {
        let picks = Picker::<u8>::default();
        picks.ask(PickKind::Press, 0.5, 0.5);
        picks.ask(PickKind::Move, 0.6, 0.5);
        picks.ask(PickKind::Move, 0.7, 0.5); // replaces the move still waiting
        picks.ask(PickKind::Release, 0.7, 0.5);
        assert!(picks.busy());
        let request = picks.next((100.0, 100.0)).expect("the press goes first");
        assert_eq!(request.tag, PickKind::Press as u32);
        // No draw reported a pick: this backend does not pick.
        picks.after_draw(
            true,
            (100.0, 100.0),
            |_| None,
            |fx, _| Some((fx * 10.0) as u8),
        );
        let done = picks.take();
        assert_eq!(
            done,
            vec![
                (PickKind::Press, Some(5)),
                (PickKind::Move, Some(7)),
                (PickKind::Release, None)
            ]
        );
        assert!(!picks.busy());
    }

    #[test]
    fn a_cpu_answer_waits_behind_gpu_picks() {
        let picks = Picker::<u8>::default();
        picks.ask(PickKind::Press, 0.5, 0.5);
        picks.answer(PickKind::Tap, Some(1), 0.2, 0.2);
        assert!(
            picks.take().is_empty(),
            "the tap must not overtake the press"
        );
        assert_eq!(
            picks.next((10.0, 10.0)).map(|r| r.tag),
            Some(PickKind::Press as u32)
        );
    }
}
