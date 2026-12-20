//! Callback pacing in Windows release builds. Includes hosting and scheduling.
//! Measurement starts on first callback at or after warm-up, never before.
use std::{fmt::Write, path::PathBuf};

pub struct Timing {
    path: PathBuf,
    seconds: f64,
    first: Option<f64>,
    last: Option<f64>,
    measured_from: Option<f64>,
    startup: Vec<f64>,
    intervals: Vec<f64>,
}

impl Timing {
    pub fn new(path: PathBuf, seconds: f64) -> Self {
        let seconds = if seconds.is_finite() {
            seconds.clamp(1., 600.)
        } else {
            10.
        };
        Self {
            path,
            seconds,
            first: None,
            last: None,
            measured_from: None,
            startup: Vec::with_capacity(300),
            intervals: Vec::with_capacity((seconds * 120.) as usize),
        }
    }

    pub fn tick(&mut self, ms: f64) -> bool {
        let first = *self.first.get_or_insert(ms);
        let Some(prev) = self.last.replace(ms) else {
            return false;
        };
        if let Some(start) = self.measured_from {
            self.intervals.push(ms - prev);
            return ms - start >= self.seconds * 1000.;
        }
        self.startup.push(ms - prev);
        if ms - first >= 3000. {
            self.measured_from = Some(ms);
        }
        false
    }

    pub fn save(&self, size: (f32, f32), repeat: bool) -> std::io::Result<()> {
        let mut trace = String::from("phase,callback_ms\n");
        for (phase, values) in [("warmup", &self.startup), ("measured", &self.intervals)] {
            for dt in values {
                writeln!(trace, "{phase},{dt:.4}").unwrap();
            }
        }
        let mut trace_path = self.path.clone().into_os_string();
        trace_path.push(".frames.csv");
        std::fs::write(trace_path, trace)?;
        let mut v = self.intervals.clone();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        let fps = 1000. * n as f64 / v.iter().sum::<f64>();
        let long = v.iter().filter(|&&dt| dt > 25.).count();
        let missed: usize = v
            .iter()
            .map(|dt| ((dt * 0.06).round() as usize).saturating_sub(1))
            .sum();
        let cold = self.startup.iter().copied().fold(0., f64::max);
        let report = format!(
            "callbacks={n} fps={fps:.2} median_ms={:.2} p95_ms={:.2} p99_ms={:.2} over25={long} missed60={missed} max_ms={:.2} points={:.0}x{:.0} loop={repeat} warmup_ms={:.2} warmup_max_ms={cold:.2}\n",
            v[n / 2],
            v[n * 95 / 100],
            v[n * 99 / 100],
            v[n - 1],
            size.0,
            size.1,
            self.startup.iter().sum::<f64>()
        );
        std::fs::write(&self.path, report)
    }
}

#[test]
fn crossing_warmup_is_excluded_but_later_stalls_are_kept() {
    let mut run = Timing::new(PathBuf::new(), 1.);
    assert!(!run.tick(0.));
    assert!(!run.tick(3207.));
    assert!(!run.tick(3223.));
    assert!(!run.tick(4206.));
    assert!(run.tick(4223.));
    assert_eq!(run.startup, [3207.]);
    assert_eq!(run.intervals, [16., 983., 17.]);
}
