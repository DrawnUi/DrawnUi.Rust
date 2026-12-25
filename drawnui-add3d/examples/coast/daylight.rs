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

/// The lighting a time of day leaves in the world, for fading from one time to the next.
#[derive(Clone)]
pub(super) struct DayLight {
    sun_direction: glam::Vec3,
    sun_color: glam::Vec3,
    sky_light: glam::Vec3,
    ground_light: glam::Vec3,
    fog: Option<(glam::Vec3, f32, f32)>,
    scene: std::collections::BTreeMap<String, drawnui_add3d::world::Uniform>,
    sky: Vec<std::collections::BTreeMap<String, drawnui_add3d::world::Uniform>>,
}

impl DayLight {
    pub(super) fn read(w: &mut drawnui_add3d::world::World3D, skies: [drawnui_add3d::world::MaterialId; 2]) -> Self {
        Self {
            sun_direction: w.sun_direction,
            sun_color: w.sun_color,
            sky_light: w.sky_light,
            ground_light: w.ground_light,
            fog: w.fog,
            scene: w.scene_uniforms.clone(),
            sky: skies.iter().map(|&id| w.material_mut(id).uniforms.clone()).collect(),
        }
    }

    /// Mixes this (old) lighting into the new one the world holds: `k` 0 = old, 1 = new.
    /// Numbers blend; switches and the fog's presence change halfway.
    pub(super) fn mix_into(&self, w: &mut drawnui_add3d::world::World3D, skies: [drawnui_add3d::world::MaterialId; 2], k: f32) {
        use drawnui_add3d::world::Uniform;
        let k = k * k * (3. - 2. * k);
        w.sun_direction = self.sun_direction.lerp(w.sun_direction, k).normalize_or_zero();
        w.sun_color = self.sun_color.lerp(w.sun_color, k);
        w.sky_light = self.sky_light.lerp(w.sky_light, k);
        w.ground_light = self.ground_light.lerp(w.ground_light, k);
        w.fog = match (self.fog, w.fog) {
            (Some(a), Some(b)) => Some((a.0.lerp(b.0, k), a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)),
            (old, new) => if k < 0.5 { old } else { new },
        };
        let blend = |old: &std::collections::BTreeMap<String, Uniform>, new: &mut std::collections::BTreeMap<String, Uniform>| {
            for (name, value) in new.iter_mut() {
                match (old.get(name), value) {
                    (Some(Uniform::Float(a)), Uniform::Float(b)) => *b = *a + (*b - *a) * k,
                    (Some(a @ Uniform::Int(_)), b) if k < 0.5 => *b = a.clone(),
                    _ => {}
                }
            }
        };
        blend(&self.scene, &mut w.scene_uniforms);
        for (old, &id) in self.sky.iter().zip(&skies) {
            blend(old, &mut w.material_mut(id).uniforms);
        }
    }
}
