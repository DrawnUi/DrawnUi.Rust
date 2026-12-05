//! `Cx::queue_gpu_task` (DrawnUI `Super.QueueGpuTask`): GPU work after frames that belongs to no
//! control. On a canvas without a GPU context (the headless host) a task is never called, and a
//! queued task does not keep frames coming.

use std::cell::Cell;
use std::rc::Rc;

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::{IdleGpu, IdleGpuCx};

#[derive(Default)]
struct App;

#[test]
fn a_gpu_task_is_never_called_without_a_gpu_and_asks_for_no_frames() {
    let mut host = Headless::new(Ui::new(App, |_app: &mut App| SkiaLayout::new().fill()), 100, 100, 1.0);
    host.settle();
    let calls = Rc::new(Cell::new(0));
    let counted = calls.clone();
    host.ui.tree.cx().queue_gpu_task(move |_cx: &mut IdleGpuCx| {
        counted.set(counted.get() + 1);
        IdleGpu::Wait
    });
    // One frame for the queue, then rest: settle returns.
    host.settle();
    assert_eq!(calls.get(), 0, "no GPU context: never called");
    assert!(!host.ui.needs_frame(), "a waiting task on the CPU keeps no frames coming");
}
