#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum TimeOfDay {
    #[default]
    Midday,
    Sundown,
    Night,
    Midnight,
    Local,
    Sunrise,
}

impl TimeOfDay {
    pub const ALL: [Self; 6] = [
        Self::Midday,
        Self::Sundown,
        Self::Night,
        Self::Midnight,
        Self::Local,
        Self::Sunrise,
    ];

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        ["Midday", "Sundown", "Night", "Midnight", "Local", "Sunrise"][self as usize]
    }

    pub fn light(self, fallback: u8) -> u8 {
        match self {
            Self::Midday => fallback,
            Self::Sunrise => 2,
            Self::Sundown => 4,
            Self::Night => 5,
            Self::Midnight => 6,
            Self::Local => Self::at(hour()).light(3),
        }
    }

    fn at(hour: u8) -> Self {
        match hour {
            5..=7 => Self::Sunrise,
            8..=16 => Self::Midday,
            17..=19 => Self::Sundown,
            20..=22 | 4 => Self::Night,
            _ => Self::Midnight,
        }
    }
}

#[cfg(target_os = "emscripten")]
fn hour() -> u8 {
    unsafe extern "C" {
        fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
    }
    unsafe { emscripten_run_script_int(c"new Date().getHours()".as_ptr()) as u8 }
}

#[cfg(windows)]
fn hour() -> u8 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut time = [0; 8];
    // SYSTEMTIME contains eight WORDs. wHour follows year, month, weekday and day.
    unsafe {
        GetLocalTime(&mut time);
    }
    time[4] as u8
}

#[cfg(all(unix, not(target_os = "emscripten")))]
fn hour() -> u8 {
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        if libc::localtime_r(&now, local.as_mut_ptr()).is_null() {
            return 12;
        }
        local.assume_init().tm_hour as u8
    }
}

#[test]
fn local_clock_cycle() {
    assert!(hour() < 24);
    for (h, p) in [(0, 6), (6, 2), (12, 3), (18, 4), (21, 5), (23, 6)] {
        assert_eq!(TimeOfDay::at(h).light(3), p);
    }
}
