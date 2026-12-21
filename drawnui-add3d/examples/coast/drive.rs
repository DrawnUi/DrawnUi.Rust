use super::*;
use std::f32::consts::TAU;

fn coast_heading(s: f32) -> f32 {
    let a = s.rem_euclid(1536.) * TAU / 1536.;
    -(a - 0.37 * (2. * a).sin() + 0.132 * (4. * a + 1.8).sin() + 0.074 * (6. * a - 2.2).sin())
}

// Fit only the new headland. Hermite knots give station, yaw and curvature.
// Integrated at metre midpoints, displacement matches old 560..960 m arc
// (4.03268, 388.87384) with matching tangent and curvature at both joins.
pub(super) fn heading(s: f32) -> f32 {
    let s = s.rem_euclid(LAP);
    if s < 560. {
        return coast_heading(s);
    }
    if s >= tunnel::ENTRY {
        return coast_heading(s - (LAP - 1536.));
    }
    const K: [(f32, f32, f32); 11] = [
        (560., -2.462519788, -0.0053629203),
        (685., -1.663760313, 0.01034427879),
        (825., -1.029482081, -0.00279094026),
        (965., -2.182751339, -0.01030175402),
        (1060., -2.973969226, -0.00527699222),
        (1244., -3.448873617, -0.00518835326),
        (1340., -4.24826695, -0.01047701738),
        (1460., -5.235811281, -0.00228289056),
        (1550., -4.933407729, 0.00741154218),
        (1660., -3.888509654, 0.01066737704),
        (1728., -3.471992012, -0.00311295006),
    ];
    let i = K.partition_point(|k| k.0 <= s);
    let (a, u, du) = K[i - 1];
    let (b, v, dv) = K[i];
    let t = (s - a) / (b - a);
    u + (v - u) * t * t * (3. - 2. * t) + (b - a) * t * (1. - t) * (du * (1. - t) - dv * t)
}

// Level bridge deck with eased grades on both approaches.
pub(super) fn altitude(s: f32) -> f32 {
    let d = (s.rem_euclid(LAP) - crossing::MID).abs();
    let t = ((510. - d) / 354.).clamp(0., 1.);
    24. * t * t * (3. - 2. * t)
}

#[test]
fn original_coast_and_tunnel_alignment() {
    let mut p = glam::DVec3::ZERO;
    for i in 0..1536 {
        let s = i as f32;
        if i <= 560 || i >= 960 {
            let mapped = if i <= 560 { s } else { s + LAP - 1536. };
            assert!(point(mapped, 0., 0.).distance(p.as_vec3()) < 0.002, "{s}");
            assert!((heading(mapped) - coast_heading(s)).abs() < 0.00001);
        }
        let (sn, cs) = coast_heading(s + 0.5).sin_cos();
        p += v(-sn, 0., -cs).as_dvec3();
    }
}

pub(super) fn grade(s: f32) -> f32 {
    (altitude(s + 1.) - altitude(s - 1.)) * 0.5
}

pub(super) fn road_rotation(s: f32, yaw: f32) -> Quat {
    let h = heading(s);
    Quat::from_rotation_y(h) * Quat::from_rotation_x(grade(s).atan())
        * Quat::from_rotation_y(yaw - h)
}
fn direction(s: f32) -> Vec3 {
    let (sin, cos) = heading(s).sin_cos();
    v(-sin, 0., -cos)
}
pub(super) fn point(s: f32, x: f32, y: f32) -> Vec3 {
    static PATH: std::sync::OnceLock<Vec<Vec3>> = std::sync::OnceLock::new();
    let path = PATH.get_or_init(|| {
        let mut p = vec![Vec3::ZERO];
        let mut sum = glam::DVec3::ZERO;
        for i in 0..LAP as usize {
            sum += direction(i as f32 + 0.5).as_dvec3();
            p.push(sum.as_vec3());
        }
        *p.last_mut().unwrap() = Vec3::ZERO;
        p
    });
    let s = s.rem_euclid(LAP);
    let i = (s as usize).min(path.len() - 2);
    let t = s - i as f32;
    let k = t * (1. - t);
    let p = path[i].lerp(path[i + 1], t * t * (3. - 2. * t)) + direction(i as f32) * (k * (1. - t))
        - direction(i as f32 + 1.) * (k * t);
    let (sn, cs) = heading(s).sin_cos();
    p + v(cs * x, y + altitude(s), -sn * x)
}

pub(super) fn rev_band(speed: u32) -> (usize, f32) {
    continuous_revs(speed as f32)
}

// Keep gear changes on HUD boundaries while audio follows fractional km/h.
pub(super) fn continuous_revs(speed: f32) -> (usize, f32) {
    let rounded = speed.round() as u32;
    let gear = [46, 85, 126, 167, 211]
        .iter()
        .filter(|&&x| rounded > x)
        .count();
    (
        gear,
        (speed / [49., 90., 133., 176., 220., 253.][gear]).clamp(0.11, 1.),
    )
}
#[derive(Clone, Default)]
pub(super) struct Controls {
    held: Rc<Cell<u8>>,
    pub pan: Rc<Cell<u8>>,
    pub pedals: Rc<Cell<u8>>,
    pub pedal_bounds: Rc<Cell<Option<[f32; 4]>>>,
    pub gas_press: Rc<Cell<bool>>,
    pub manual: Rc<Cell<bool>>,
    pub map: Rc<Cell<f32>>,
    jump: Rc<Cell<bool>>,
    reset: Rc<Cell<bool>>,
    pub speed: Rc<Cell<u32>>,
    pub needle: Rc<Cell<f32>>,
    pub abs_off: Rc<Cell<bool>>,
    pub abs_tail: Rc<Cell<bool>>,
    pub abs_active: Rc<Cell<bool>>,
    pub lap: Rc<Cell<u32>>,
    pub racing: Rc<Cell<bool>>,
    pub start_signal: Rc<Cell<Option<f32>>>,
    pub result_age: Rc<Cell<f32>>,
    pub finish_ms: Rc<Cell<u32>>,
    pub tenths: Rc<Cell<u32>>,
    pub best: Rc<Cell<u32>>,
    pub camera: Rc<Cell<u8>>,
    pub place: Rc<Cell<u32>>,
}
impl Controls {
    pub fn race(&self, pause: &Cell<bool>) {
        self.clear();
        self.jump.set(false);
        self.manual.set(true);
        self.finish_ms.set(0);
        self.racing.set(true);
        self.reset.set(true);
        pause.set(false);
    }
    pub fn key(&self, k: &str, down: bool, pause: &Cell<bool>, repeat: bool) -> bool {
        let mask = match k {
            "KeyA" | "ArrowLeft" => 1,
            "KeyD" | "ArrowRight" => 2,
            "KeyW" | "ArrowUp" => 4,
            "KeyS" | "ArrowDown" => 8,
            "KeyT" => {
                if down && !repeat {
                    self.jump.set(true);
                    pause.set(false);
                }
                return true;
            }
            "KeyC" => {
                if down && !repeat {
                    self.cycle_view();
                }
                return true;
            }
            "KeyR" | "KeyM" | "KeyP" => {
                if down && !repeat {
                    self.clear();
                    match k {
                        "KeyR" => {
                            self.race(pause);
                        }
                        "KeyM" => self.manual.set(!self.manual.get()),
                        _ => pause.set(!pause.get()),
                    }
                }
                return true;
            }
            _ => return false,
        };
        if down {
            if mask == 4 && !repeat && !pause.get() && !self.gas_held() {
                self.gas_press.set(true);
            }
            self.manual.set(true);
            self.held.set(self.held.get() | mask);
        } else {
            self.held.set(self.held.get() & !mask);
        }
        true
    }
    pub fn discontinuity(&self) -> bool {
        self.reset.get() || self.jump.get()
    }
    pub fn cycle_view(&self) {
        self.camera.set((self.camera.get() + 1) % 4);
    }
    pub fn gas_held(&self) -> bool {
        (self.held.get() | self.pedals.get()) & 4 != 0
    }
    pub fn braking(&self) -> bool {
        (self.held.get() | self.pedals.get()) & 8 != 0
    }
    pub fn clear(&self) {
        self.abs_tail.set(false);
        self.abs_active.set(false);
        self.held.set(0);
        self.pedals.set(0);
        self.pan.set(0);
        self.gas_press.set(false);
    }
}
// Hold contact across physics substeps, with separate release times per car.
// Slot 0 represents roadside barriers.
#[derive(Default)]
pub(super) struct Contacts {
    release: [f32; GRID],
    pub hit: f32,
    pub wall: bool,
    pub scrape: f32,
    pub skid: f32,
    // Dry at zero, water toward +1 and packed snow toward -1.
    pub tire_surface: f32,
    pub abs_pulse: f32,
}

impl Contacts {
    fn touch(&mut self, id: usize, closing: f32, slip: f32) {
        if self.release[id] <= 0. && closing > 0.65 && closing > self.hit {
            self.hit = closing;
            self.wall = id == 0;
        }
        self.release[id] = 0.13;
        self.scrape = self.scrape.max((slip / 38.).clamp(0., 1.));
    }
}

// Traces carried into both portals are cosmetic. Tires grip dry pavement
// throughout the covered section, including when braking across a portal.
fn road_grip(weather: Weather, s: f32) -> f32 {
    if (tunnel::ENTRY..=tunnel::EXIT).contains(&s.rem_euclid(LAP)) {
        return 1.;
    }
    let loss = match weather {
        Weather::Wet => 0.12,
        Weather::Rain => 0.15,
        Weather::Snow => 0.45,
        _ => return 1.,
    };
    1. - loss
}

fn tire_grip(weather: Weather, s: f32, x: f32, yaw: f32, speed: f32) -> f32 {
    let base = road_grip(weather, s);
    if base == 1. || speed <= 10. { return base; }
    let (sn, cs) = (yaw - heading(s)).sin_cos();
    let mut water = 0.;
    for axle in [-1.32, 1.32] {
        for side in [-0.91, 0.91] {
            water += landscape::tire_water(x + cs * side - sn * axle, s + sn * side + cs * axle);
        }
    }
    let speed_factor = ((speed - 10.) / 40.).clamp(0., 1.);
    let puddle_loss = if weather == Weather::Snow { 0.06 } else { 0.07 };
    base - puddle_loss * speed_factor * (water * 0.25)
}

pub(super) struct Drive {
    pub contacts: Contacts,
    pub load: f32,
    pub progress: f64,
    pub traffic: [Rival; GRID],
    pub speed: f32,
    pub x: f32,
    pub yaw: f32,
    pub(super) grip: f32,
    pub brakes: brakes::Brakes,
    steer: f32,
    settle: f32,
    hard_brake_time: f32,
    last_hard_turn: f32,
    turn_memory: f32,
    countersteered: bool,
    reversal: f32,
    pub(super) camera_shift: f32,
    elapsed: f64,
    lap_start: f64,
    valid: bool,
    pub sparks: sparks::Sparks,
    grid_wait: f32,
    pub draw: u64,
    on_grid_route: bool,
    pub teams: [usize; GRID],
    previous_manual: bool,
}
#[derive(Clone, Copy)]
pub(super) struct Rival {
    pub s: f64,
    pub x: f32,
    pub speed: f32,
    pub vx: f32,
    lane: f32,
    skill: f32,
    launch: f32,
    attack: f32,
    timer: f32,
    seed: i32,
}
fn gap(from: f64, to: f64) -> f32 {
    ((to - from) as f32 + LAP * 0.5).rem_euclid(LAP) - LAP * 0.5
}
pub(super) const fn grid_slot(i: usize) -> (f32, f32) {
    if i == 0 {
        (0., 0.)
    } else {
        (6. + i as f32 * 7.2, if i % 2 == 0 { -3.1 } else { 3.1 })
    }
}
impl Rival {
    fn new(i: usize) -> Self {
        let seed = i as i32 * 509 + 17;
        let (s, lane) = grid_slot(i);
        Self {
            s: s as f64,
            x: lane,
            vx: 0.,
            lane,
            speed: 35. + 8. * noise(seed),
            skill: if i == 0 { 0.72 } else { noise(seed + 1) },
            launch: 0.,
            attack: noise(seed+3),
            timer: 1. + noise(seed + 2) * 7.,
            seed,
        }
    }
}
pub(super) const RACE_LAPS: u32 = 3;
const TOP_SPEED: f32 = 69.;
fn full_throttle(speed: f32) -> f32 { 12. - 0.00185 * speed * speed }

// Cache absolute curvature at 1 m intervals. Sample both sides of each
// station so rapid changes in direction cannot hide the next braking zone.
fn curvature(s: f32) -> f32 {
    static BENDS: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let samples = BENDS.get_or_init(|| (0..LAP as usize).map(|i| {
        let a = heading(i as f32 - 5.);
        let b = heading(i as f32 + 5.);
        (b - a).sin().abs() * 0.1
    }).collect());
    samples[s.rem_euclid(LAP) as usize % samples.len()]
}

const LANES: [f32; 3] = [-3.5, 0., 3.5];
impl Rival {
    // Reserve a corridor across both present and intended positions. Check closing
    // speed behind as well as available braking distance ahead before committing.
    fn plan(&mut self, others: &[Rival; GRID], index: usize, desired: f32, dt: f32, manual: bool, time: f32, grip: f32) {
        if self.launch > 0. {
            self.launch -= dt;
            return;
        }
        self.timer -= dt;
        let candidates = [LANES[0], LANES[1], LANES[2], -4.7, 4.7];
        let mut openings = [100f32; 5];
        let mut blocked = false;
        let mut urgent = false;
        let mut space = 1_f32;
        for (j, o) in others.iter().enumerate() {
            if j == index {
                continue;
            }
            let g = gap(self.s, o.s);
            if !(-70.0..120.).contains(&g) {
                continue;
            }
            if index != 0 && (o.x - self.lane).abs() < 4.6 {
                space = space.min(((g.abs() - 5.) / 12.).clamp(0., 1.));
            }
            let closing = self.speed - o.speed;
            if g > 0. && (o.x - self.lane).abs().min((o.lane - self.lane).abs()) < 2.45 {
                let slow = desired - o.speed > 3.2 - 2.9 * self.attack;
                urgent |= o.speed < self.speed * 0.58 || o.speed < 7.;
                blocked |= slow && g < 17. + 22. * self.attack + closing.max(0.) * 2.1;
            }
            for (k, &side) in candidates.iter().enumerate() {
                let lo = side.min(self.x);
                let hi = side.max(self.x);
                let crosses = o.x.min(o.lane) < hi + 2.22 && o.x.max(o.lane) > lo - 2.22;
                let occupied = (o.x - side).abs().min((o.lane - side).abs()) < 2.42;
                if occupied {
                    let clearance = if g < 0. {
                        -g - 8. - (-closing).max(0.) * 1.5
                    } else {
                        g - 11. - closing.max(0.) * 1.45
                    };
                    openings[k] = openings[k].min(clearance);
                } else if crosses && g.abs() < 7. {
                    openings[k] = -1.;
                }
            }
        }
        let settled = (self.x - self.lane).abs() < if index == 0 { 0.32 } else { 0.57 };
        if blocked && (self.timer <= 0. || urgent) && (settled || self.speed < 2.) {
            let mut best = 0.;
            let mut target = self.lane;
            for (k, &side) in candidates.iter().enumerate() {
                let delta = (side - self.x).abs();
                if (k >= 3 && !urgent) || delta < 0.55 || delta > 4.98 || openings[k] <= 0. {
                    continue;
                }
                let score =
                    openings[k] + noise(self.seed + k as i32) - if k >= 3 { 1.5 } else { 0. };
                if score > best {
                    best = score;
                    target = side;
                }
            }
            if target != self.lane {
                self.lane = target;
                self.timer = 4.1 - 3.4 * self.attack;
                self.seed += 37;
            }
        }
        // Evaluate passing at intended pace, then smooth free-road throttle only.
        let mut limit = desired;
        let mut hard = desired.max(self.speed);
        let mut next_x = self.x;
        for (j, o) in others.iter().enumerate() {
            if j == index {
                continue;
            }
            let g = gap(self.s, o.s);
            if g <= 0. || g > 125. {
                continue;
            }
            let lateral = (o.x - self.x).abs();
            let in_path = (o.lane - self.lane).abs() < 2.45 || (o.x - self.lane).abs() < 2.45;
            // Once committed to a clear pass, release following brake with
            // 12 cm to spare. Holding it longer can stall lateral steering.
            if lateral < 2.30 || in_path {
                let room = if in_path {
                    13. - 5. * self.attack + (12. - o.speed).max(0.) * 0.35
                } else {
                    5.3
                };
                let safe = (o.speed * o.speed + 2. * 14. * grip * (g - room).max(0.)).sqrt();
                limit = limit.min(safe).min((o.speed + (g - room) * 1.2).max(0.));
                // Keep normal avoidance and braking. Only physical contact can
                // instantly equalize speed against a human-controlled car.
                if lateral < 2.24 && !(manual && j == 0) {
                    hard = hard.min((o.speed + (g - 5.05) / dt.max(0.0001)).max(0.));
                }
            }
        }
        let high_speed = ((self.speed - 26.) / 27.).clamp(0., 1.);
        // Some drivers launch hard but brake early. Others hesitate before
        // committing to passes even when they have superior corner pace.
        let launch_pedal = 0.41 + 0.59 * self.attack;
        let cruise_pedal = 0.60 + 0.40 * self.skill;
        let pedal = launch_pedal + high_speed * (cruise_pedal - launch_pedal);
        let throttle = full_throttle(self.speed) * pedal - 9.81 * grade(self.s.rem_euclid(LAP as f64) as f32);
        self.speed = (self.speed + (limit - self.speed).clamp(-18. * grip * dt, throttle * dt))
            .min(hard).min(TOP_SPEED);
        // No lateral translation at rest. At low speed a turn needs several
        // metres of forward clearance; leave this space when queuing.
        let max_vx = (self.speed * 0.46).min((3.8 + 1.9 * self.attack) * grip.sqrt());
        // Keep lane reservations fixed. Ease small steering corrections out near shoulders.
        let phase = index as f32 * 2.4;
        let correction = if index == 0 {
            0.17 * (time * (0.73 + 0.19 * noise(0))).sin() + 0.09 * (time * 1.39).sin()
        } else {
            // Vary phase and cadence separately for each car. Keep a smaller
            // movement envelope alongside traffic, even when speeds match.
            let rate = 0.9 + 0.35 * noise(index as i32);
            let rhythm = time * rate + phase + 0.42 * (time * 0.62 - phase).sin();
            (0.33 * rhythm.sin() + 0.15 * (time * rate * 1.89 - phase).sin()
                + 0.06 * (time * 2.67 + phase).sin()) * (0.48 + 0.52 * space)
        };
        let drift = correction
            * ((4.7 - self.lane.abs()) / 1.2).clamp(0., 1.)
            * (self.speed / 15.).min(1.);
        let target = ((self.lane + drift - self.x) * 2.9).clamp(-max_vx, max_vx);
        self.vx += (target - self.vx).clamp(-10. * grip * dt, 10. * grip * dt);
        self.vx = self.vx.clamp(-max_vx, max_vx);
        next_x += self.vx * dt;
        for (j, o) in others.iter().enumerate() {
            if j == index {
                continue;
            }
            let g = gap(self.s, o.s);
            if g.abs() < 5.4
                && (next_x - o.x).abs() < 2.20
                && (next_x - o.x).abs() < (self.x - o.x).abs()
            {
                next_x = self.x;
                self.vx = 0.;
            }
        }
        self.x = next_x;
    }
}
impl Default for Drive {
    fn default() -> Self {
        Self {
            progress: 0.,
            traffic: std::array::from_fn(Rival::new),
            speed: SPEED,
            load: 0.4,
            contacts: Default::default(),
            x: 0.,
            yaw: heading(0.),
            grip: 1.,
            brakes: Default::default(),
            steer: 0.,
            settle: 0.,
            hard_brake_time: 0.,
            last_hard_turn: 0.,
            turn_memory: 0.,
            countersteered: false,
            reversal: 0.,
            camera_shift: 0.,
            elapsed: 0.,
            lap_start: 0.,
            valid: false,
            sparks: Default::default(),
            grid_wait: 0.,
            draw: 0,
            on_grid_route: false,
            teams: std::array::from_fn(|i| i % PAINTS.len()),
            previous_manual: false,
        }
    }
}
// Keep timing stripe at original location with shorter grid.
pub(super) const GRID_ORIGIN: f32 = 39.6;
pub(super) const FINISH_HOLD: f32 = 0.35;
pub(super) const RESULT_SECONDS: f32 = 5.;

// Keep actual crossing speed across camera cut, independent of frame rate.
pub(super) fn finish_travel(age: f32, speed: f32) -> f32 {
    age * speed
}

fn shuffle<T>(items: &mut [T], seed: &mut u64) {
    for i in (1..items.len()).rev() {
        *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = *seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        items.swap(i, ((z ^ (z >> 31)) % (i as u64 + 1)) as usize);
    }
}

impl Drive {
    pub(super) fn rolling_start() -> Self {
        let mut d = Self {
            progress: GRID_ORIGIN as f64,
            yaw: heading(GRID_ORIGIN),
            ..Self::default()
        };
        for r in &mut d.traffic {
            r.s += GRID_ORIGIN as f64;
        }
        d
    }
    pub(super) fn prepare_finish(&mut self, c: &Controls, place: usize) {
        c.manual.set(true);
        self.grid_wait = 0.;
        self.elapsed = 125.;
        self.lap_start = 84.;
        self.progress = (START_LINE + RACE_LAPS as f32 * LAP - 16.) as f64;
        self.yaw = heading(self.progress as f32);
        self.x = if place == 3 { 0. } else { 2.6 };
        self.speed = 28.;
        for (i,r) in self.traffic.iter_mut().enumerate().skip(1) {
            r.s=self.progress+if i < place {i as f64*17.} else {-(i as f64)*16.};
            r.speed=28.;
            r.launch=0.;
        }
    }
    // Positive seconds until launch, then negative seconds since green.
    pub(super) fn start_signal(&self) -> Option<f32> {
        if self.grid_wait > 0. {
            Some(self.grid_wait)
        } else if self.elapsed < 0.8 {
            Some(-(self.elapsed as f32))
        } else {
            None
        }
    }

    pub(super) fn standing_start(c: &Controls) -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default().as_nanos() as u64;
        Self::draw_grid(c, seed)
    }
    fn draw_grid(c: &Controls, mut seed: u64) -> Self {
        let mut d = Self::rolling_start();
        // Node 0 carries cockpit, HUD and player controls. Shuffle places and
        // teams independently so every livery can start on either end of grid.
        shuffle(&mut d.teams, &mut seed);
        let mut slots: [usize; GRID] = std::array::from_fn(|i| i);
        shuffle(&mut slots, &mut seed);
        // Pace, willingness to pass and reaction time (seconds after green).
        let mut drivers = [
            (1.,1.,0.05), (0.98,0.94,0.14), (0.91,0.63,0.27),
            (0.82,0.82,0.19), (0.74,0.97,0.08), (0.69,0.45,0.45),
            (0.58,0.73,0.32), (0.48,0.33,0.58), (0.37,0.64,0.43),
            (0.19,0.22,0.86), (0.06,0.06,1.22),
        ];
        shuffle(&mut drivers, &mut seed);
        d.draw = seed;
        d.on_grid_route = true;
        for (i, r) in d.traffic.iter_mut().enumerate() {
            let (s,x) = grid_slot(slots[i]);
            r.s = (s + GRID_ORIGIN) as f64;
            r.x = x;
            r.lane = x;
            if i != 0 {
                (r.skill,r.attack,r.launch) = drivers[i-1];
                r.timer = 0.25 + 2.5 * (1. - r.attack);
            } else {
                r.attack = 0.8;
                r.timer = 0.6;
            }
        }
        d.progress = d.traffic[0].s;
        d.x = d.traffic[0].x;
        d.yaw = heading(d.progress as f32);
        d.speed = 0.;
        d.load = 0.;
        d.grid_wait = 3.;
        for car in &mut d.traffic { car.speed = 0.; }
        c.map.set(d.progress as f32);
        c.finish_ms.set(0);
        c.result_age.set(0.);
        c.lap.set(1);
        c.place.set((GRID - slots[0]) as u32);
        c.speed.set(0);
        c.tenths.set(0);
        c.abs_active.set(false);
        d
    }

    #[cfg(test)]
    fn update(&mut self, c: &Controls, dt: f32) {
        self.drive_in(c, dt, Weather::Dry);
    }
    #[cfg(test)]
    pub(super) fn drive_in(&mut self, c: &Controls, dt: f32, weather: Weather) {
        self.drive_mixed(c, dt, weather, weather::WeatherMix::new(weather));
    }
    pub(super) fn drive_mixed(&mut self, c: &Controls, dt: f32, weather: Weather, mix: weather::WeatherMix) {
        self.contacts.hit = 0.;
        self.contacts.abs_pulse = 0.;
        for remaining in &mut self.contacts.release {
            *remaining = (*remaining - dt).max(0.);
        }
        self.contacts.scrape = (self.contacts.scrape - dt * 6.).max(0.);
        // Limit collision travel at 69 m/s even if redraw stalls.
        let steps = (dt * 120.).ceil().max(1.) as usize;
        for _ in 0..steps {
            self.tick(c, dt / steps as f32, weather, mix);
        }
    }

    // Keep tangential velocity on side contact. Release steering into free space
    // immediately, but bleed yaw into contact normal over multiple frames.
    fn slide(&mut self, s: f32, inward: f32, dt: f32, drag: f32) {
        let err = self.yaw - heading(s);
        let angle = err.sin().atan2(err.cos()) * inward;
        if angle > 0. {
            let correction = (angle * 9.).min(1.14) * dt;
            self.yaw -= inward * correction.min(angle);
            self.speed = (self.speed - dt * drag * (0.18 + angle.min(0.65) * 2.4)).max(0.);
        }
        if self.steer * inward < 0. {
            self.steer *= (-24. * dt).exp();
        }
    }
    fn steering_effort(&self) -> f32 {
        let smooth = |x: f32| x * x * (3. - 2. * x);
        self.steer.signum() * smooth(self.steer.abs()) * (1. - 0.22 * smooth(self.settle))
    }

    fn yaw_limit(&self) -> f32 {
        1.25 * (self.speed * 0.041).min(0.51 + 0.003 * self.speed)
    }

    // Bicycle model with 2.64 m wheelbase. Positive input turns toward +X.
    pub(super) fn front_angle(&self) -> f32 {
        -(2.64 * self.steering_effort() * self.yaw_limit() / self.speed.max(0.1)).atan()
    }

    fn steering_rate(&mut self, input: f32, mut dt: f32) -> f32 {
        if input == 0. || input * self.steer < 0. {
            let release = if input == 0. { 0.1 } else { 0.06 };
            let neutral = self.steer.abs() * release;
            if dt >= neutral {
                dt -= neutral;
                self.steer = 0.;
                self.settle = 0.;
            } else {
                self.steer -= self.steer.signum() * dt / release;
                dt = 0.;
            }
        }
        let remaining = (1. - self.steer.abs()) * 0.20;
        if input != 0. && dt > remaining {
            self.settle = (self.settle + (dt - remaining) / 0.35).min(1.);
        }
        self.steer = (self.steer + input * dt / 0.20).clamp(-1., 1.);
        self.steering_effort() * self.yaw_limit()
    }

    // Same engine for every Shaka. Driver confidence determines corner
    // speed and braking margin, independent of player position.
    fn race_target(&self, s: f32, driver: usize, grip: f32) -> f32 {
        let skill = self.traffic[driver].skill;
        // Engines are identical. Less confident drivers lift earlier on
        // straights, brake sooner and leave more grip in reserve at apex.
        let comfort = 44. + 25. * skill;
        let lateral = 14. + 24. * skill;
        let braking = 7. + 10. * skill;
        let mut squared = comfort * comfort;
        for i in 0..=15 {
            let ahead = i as f32 * 10.;
            let k = curvature(s + ahead);
            if k > 0.0001 {
                squared = squared.min(lateral / k + 2. * braking * (ahead - 5.).max(0.));
            }
        }
        (squared * grip).sqrt()
    }
    fn tick(&mut self, c: &Controls, dt: f32, weather: Weather, mix: weather::WeatherMix) {
        if c.reset.replace(false) {
            *self = Self::draw_grid(c, self.draw);
            self.previous_manual = true;
        }
        if c.jump.get() {
            self.on_grid_route = false;
            c.finish_ms.set(0);
        }
        c.racing.set(self.on_grid_route && c.manual.get());
        if c.finish_ms.get() != 0 {
            let age = c.result_age.get() + dt;
            c.result_age.set(age);
            if age >= FINISH_HOLD + RESULT_SECONDS {
                c.clear();
                c.manual.set(false);
                c.racing.set(false);
                *self = Self::draw_grid(c, self.draw);
            }
            return;
        }
        if self.grid_wait > 0. {
            self.grid_wait = (self.grid_wait - dt).max(0.);
            return;
        }
        self.sparks.step(dt);
        if c.jump.replace(false) {
            self.sparks = Default::default();
            let advance = tunnel::APPROACH as f64 - self.progress;
            self.progress += advance;
            for car in &mut self.traffic {
                car.s += advance;
            }
            self.x = 0.;
            self.yaw = heading(tunnel::APPROACH);
            self.camera_shift = 0.;
            self.valid = false;
            self.steer = 0.;
            self.settle = 0.;
        }
        let manual = c.manual.get();
        if self.previous_manual != manual {
            self.valid = false;
            self.previous_manual = manual;
        }
        let held = c.held.get() | c.pan.get() | c.pedals.get();
        let old = self.progress;
        let start = old.rem_euclid(LAP as f64) as f32;
        let initial_yaw = self.yaw;
        let surface = mix.average(|weather| if manual {
            tire_grip(weather, start, self.x, self.yaw, self.speed)
        } else {
            road_grip(weather, start)
        });
        // Smooth grip changes across puddle edges without delaying input.
        // Never carry a smoothed puddle penalty onto fully sheltered road.
        self.grip = if surface == 1. {
            1.
        } else {
            self.grip + (surface - self.grip) * (1. - (-12. * dt).exp())
        };
        if self.grip >= 1. { self.contacts.abs_pulse = 0.; }
        let steering = if manual {
            ((held & 2 != 0) as i32 - (held & 1 != 0) as i32) as f32
        } else {
            (-self.x * 0.34).clamp(-1., 1.)
        };
        if !manual || held & 8 == 0 {
            self.brakes = Default::default();
        }
        let thrust = if !manual {
            0. // Autopilot integrates speed in Rival::plan.
        } else if held & 8 != 0 {
            // Brake and cornering forces share available tire grip.
            let turning = self.steering_effort().abs() * (self.speed / 20.).min(1.);
            let (decel, pulse) = self.brakes.step(dt, self.speed, self.grip, turning, !c.abs_off.get());
            self.contacts.abs_pulse = self.contacts.abs_pulse.max(pulse);
            -decel
        } else if held & 4 != 0 {
            full_throttle(self.speed)
        } else {
            -1.4 - 0.0019 * self.speed * self.speed
        };
        let prev = self.speed;
        let gravity = if manual { 9.81 * grade(start) } else { 0. };
        self.speed = (self.speed + dt * (thrust - gravity)).clamp(0., TOP_SPEED);
        let travel = (prev + self.speed) * 0.5 * dt;
        let mut ds = travel;
        let mut x = self.x;
        self.contacts.skid = 0.;
        // Use local grip so puddles and tunnel shelter affect tire sound too.
        self.contacts.tire_surface = match weather {
            Weather::Dry | Weather::Fog => 0.,
            Weather::Snow => -((1. - self.grip) / 0.45).clamp(0., 1.),
            Weather::Wet | Weather::Rain => ((1. - self.grip) / 0.21).clamp(0., 1.),
        };
        self.turn_memory = (self.turn_memory - dt).max(0.);
        if !manual || self.speed < 20. || self.turn_memory == 0. {
            self.last_hard_turn = 0.;
            self.countersteered = false;
            self.reversal = 0.;
        }
        self.reversal = (self.reversal - dt).max(0.);
        self.hard_brake_time = if self.brakes.hard() && self.speed > 22. {
            self.hard_brake_time + dt
        } else { 0. };
        if manual {
            // Free world-space yaw. Road projection measures progress, never supplies steering.
            let rate = self.steering_rate(steering, dt);
            // Estimate lateral demand before collision corrections. Remember only
            // committed steering so quick taps do not count as direction changes.
            if self.steer.abs() > 0.68 && self.speed > 20. && steering * self.steer > 0. {
                let side = self.steer.signum();
                if self.last_hard_turn != side {
                    // Count distinct turns, never refresh window by holding one side.
                    if self.countersteered {
                        self.reversal = 0.32;
                    }
                    self.countersteered = self.last_hard_turn != 0.;
                    self.last_hard_turn = side;
                    self.turn_memory = 0.58;
                }
            }
            let corner = if self.reversal > 0. {
                ((self.speed * rate.abs() - 13.) / 7.).clamp(0., 1.)
                    * ((self.steer.abs() - 0.68) / 0.22).clamp(0., 1.)
            } else { 0. };
            // Ordinary pedal holds stay quiet until pressure builds.
            let braking = ((self.hard_brake_time - 0.16) / 0.07).clamp(0., 1.)
                * ((self.speed - 22.) / 9.).clamp(0., 1.);
            let locked = (1. - self.brakes.steering_grip()) * ((self.speed - 4.) / 16.).clamp(0., 1.);
            self.contacts.skid = corner.max(0.84 * braking.max(locked));
            // Wheels still turn at the same rate. Understeer grows with
            // lateral demand and braking, while parking stays responsive.
            let demand = (self.speed * rate.abs() / 17.).min(1.);
            let combined = if held & 8 != 0 { 1.22 } else { 1. };
            let turn = rate * dt * self.brakes.steering_grip() * (1. - (1. - self.grip) * demand * combined);
            let mid = self.yaw - turn * 0.5;
            self.yaw -= turn;
            let dest = point(start, x, 0.) + v(-mid.sin(), 0., -mid.cos()) * travel;
            for _ in 0..3 {
                let s = start + ds;
                ds += (dest - point(s, 0., 0.)).dot(direction(s));
            }
            let s = start + ds;
            let (sn, cs) = heading(s).sin_cos();
            x = (dest - point(s, 0., 0.)).dot(v(cs, 0., -sn));
            if x.abs() > 5.18 {
                let closing = ((x - self.x) * x.signum() / dt.max(1e-5)).max(0.);
                self.contacts.touch(0, closing, self.speed);
                x = x.clamp(-5.18, 5.18);
                self.sparks.scrape(
                    s,
                    x + x.signum() * 1.12,
                    -x.signum(),
                    self.speed,
                    self.speed,
                );
                self.slide(s, -x.signum(), dt, 14.);
            }
            ds = ds.max(0.);
        } else {
            let mut auto = self.traffic[0];
            auto.x = x;
            auto.s = old;
            auto.speed = prev;
            let target = self.race_target(start, 0, self.grip);
            auto.plan(&self.traffic, 0, target, dt, false, self.elapsed as f32, self.grip);
            self.traffic[0] = auto;
            x = auto.x;
            self.speed = auto.speed;
            ds = self.speed * dt;
            let err = heading(start + ds) - auto.vx.atan2(self.speed.max(5.)) - self.yaw;
            self.yaw += err.sin().atan2(err.cos()) * (1. - (-13. * dt).exp());
            self.steer = 0.;
            self.settle = 0.;
        }
        // Estimate cruise pedal from acceleration plus road drag, before collisions.
        self.load = if manual {
            if thrust > 0. { 1. } else { 0. }
        } else {
            (((self.speed - prev) / dt.max(0.001) + 1.4 + 9.81 * grade(start) + 0.0019 * prev * prev) / 12.).clamp(0., 1.)
        };
        // Follow signed driver input, never collision-induced yaw. Autopilot
        // has no steering key, so use its smoothed angular velocity instead.
        let demand = if manual {
            let effort = self.steering_effort();
            effort * (0.4 + 0.6 * effort.abs())
        } else {
            ((initial_yaw - self.yaw) / dt.max(0.0001) / 0.65).clamp(-1., 1.)
        };
        let target = 0.54 * demand * (self.speed / 12.).clamp(0., 1.);
        let response = if target * self.camera_shift < 0. {
            14.
        } else {
            9.
        };
        self.camera_shift += (target - self.camera_shift) * (1. - (-response * dt).exp());
        if manual {
            let player = &mut self.traffic[0];
            player.x = x;
            player.s = old;
            player.lane = x;
            player.speed = self.speed;
            player.vx = 0.;
            player.timer = 0.;
        }
        let finish = START_LINE as f64 + RACE_LAPS as f64 * LAP as f64;
        let finishing = self.on_grid_route && old < finish && old + ds as f64 >= finish;
        let fraction = if finishing { (finish - old) / ds as f64 } else { 1. };
        let mut position = 1;
        for i in 1..GRID {
            let mut r = self.traffic[i];
            let old_side = r.x;
            let arc = r.s.rem_euclid(LAP as f64) as f32;
            let grip = mix.average(|mode| road_grip(mode, arc));
            let target = self.race_target(arc, i, grip);
            r.plan(&self.traffic, i, target, dt, manual, self.elapsed as f32, grip);
            let g = gap(old, r.s);
            let mut rival_ds = r.speed * dt;
            let ahead = g + rival_ds - ds;
            let separation = self.x - old_side;
            // Resolve on first contacted face. A side scrape must never run
            // through longitudinal bumper correction, even with rival ahead.
            if manual && (r.x - x).abs() < 2.18 && ahead.abs() < 4.85 {
                if separation.abs() >= 2.179 || (g.abs() < 4.849 && separation.abs() > 1.85) {
                    let side = separation.signum();
                    let closing = ((separation.abs() - (r.x - x).abs()) / dt.max(1e-5)).max(0.);
                    self.contacts.touch(i, closing, (r.speed - self.speed).abs() + closing);
                    self.sparks.scrape(
                        start + ds + ahead * 0.45,
                        old_side + side * 1.09,
                        side,
                        self.speed,
                        closing + (r.speed - self.speed).abs(),
                    );
                    let edge = old_side + 2.18 * side;
                    if (x - edge) * side < 0. {
                        x = edge;
                    }
                    if (x - r.x) * side < 2.18 {
                        r.x = x - side * 2.18;
                        r.vx = 0.;
                        r.lane = if r.x.abs() > 1.7 {
                            r.x.signum() * 3.4
                        } else {
                            0.
                        };
                        r.timer = 2.;
                    }
                    if manual {
                        self.slide(start + ds, side, dt, 5.);
                    }
                } else {
                    let sign = if g >= 0. { 1. } else { -1. };
                    let relative = sign * (ds - rival_ds);
                    if relative > 0. {
                        // Equal mass impulse, restitution 0.16. Apply only for
                        // remaining part of step, never rewind either car.
                        let closing = relative / dt.max(1e-6);
                        self.contacts.touch(i, closing, 0.);
                        let after = (relative - (g.abs() - 4.85).max(0.)).max(0.);
                        let impulse = (0.58 * closing)
                            .min(if sign > 0. {
                                self.speed.min(69. - r.speed)
                            } else {
                                r.speed.min(69. - self.speed)
                            })
                            .max(0.);
                        let transfer = sign * impulse;
                        self.speed -= transfer;
                        r.speed += transfer;
                        let distance = sign * after * 0.58;
                        ds -= distance;
                        rival_ds += distance;
                        self.traffic[0].speed = self.speed;
                        self.sparks.impact(
                            start + ds + sign * 2.38,
                            (x + r.x) * 0.5,
                            (2.18 - (x - r.x).abs()) * 0.5,
                            self.speed,
                            closing,
                            sign,
                        );
                    }
                }
            }
            // Compare all entrants at exact crossing time, including close finishes.
            if r.s + fraction * rival_ds as f64 > old + fraction * ds as f64 { position += 1; }
            r.s += rival_ds as f64;
            self.traffic[i] = r;
        }
        self.x = x.clamp(-5.18, 5.18);
        self.progress += ds as f64;
        // Keep physical path coordinates for traffic and scenery. Only timing
        // uses distance from the checkered stripe.
        let relative = self.progress - START_LINE as f64;
        let lap = (relative / LAP as f64).floor();
        let crossing = START_LINE as f64 + lap * LAP as f64;
        if old < crossing {
            let split = self.elapsed + (crossing - old) / (self.progress - old) * dt as f64;
            let result = ((split - self.lap_start) * 1000.).round() as u32;
            if lap > 0. && self.valid && manual && (c.best.get() == 0 || result < c.best.get()) {
                c.best.set(result);
            }
            self.lap_start = split;
            self.valid = manual;
        }
        self.elapsed += dt as f64;
        c.map.set((self.progress % LAP as f64) as f32);
        c.lap.set(lap as u32 + 1);
        if self.speed < 3.5 { self.brakes = Default::default(); }
        c.abs_active.set(self.brakes.active());
        c.speed.set((self.speed * 3.6).round() as u32);
        c.tenths.set(if relative < 0. {
            0
        } else {
            ((self.elapsed - self.lap_start) * 10.) as u32
        });
        c.place.set(position);
        if finishing && !manual {
            *self = Self::draw_grid(c, self.draw);
        } else if finishing {
            c.lap.set(RACE_LAPS);
            c.result_age.set(0.);
            c.finish_ms.set(((self.elapsed - (1. - fraction) * dt as f64) * 1000.).round().max(1.) as u32);
            c.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abs_follows_keyboard_and_pedal_braking() {
        for weather in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow] {
            let c = Controls::default();
            c.manual.set(true);
            for input in [&c.held, &c.pedals] {
                let mut d = Drive::default();
                d.speed = 40.;
                d.grip = road_grip(weather, 0.);
                for (i, car) in d.traffic.iter_mut().enumerate().skip(1) {
                    car.s = 500. + i as f64 * 15.;
                }
                input.set(8);
                let mut pulses = 0;
                for frame in 0..72 {
                    d.drive_in(&c, 1. / 60., weather);
                    if d.contacts.abs_pulse > 0. {
                        assert!(frame >= 24 && c.abs_active.get());
                        assert!(d.brakes.rolling() < 1.);
                        pulses += 1;
                    }
                }
                if weather == Weather::Dry {
                    assert_eq!(pulses, 0);
                    assert!(!c.abs_active.get());
                } else {
                    assert!((2..=3).contains(&pulses));
                }
                input.set(0);
                d.drive_in(&c, 1. / 60., weather);
                assert!(!c.abs_active.get());
                assert_eq!(d.contacts.abs_pulse, 0.);
                assert_eq!(d.brakes.rolling(), 1.);
            }
        }
    }

    #[test]
    fn compare_abs_stops() {
        let mut last = [0.; 2];
        for weather in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow] {
            let mut distances = [0.; 2];
            for (index, off) in [false, true].into_iter().enumerate() {
                let c = Controls::default();
                c.manual.set(true);
                c.abs_off.set(off);
                c.held.set(8);
                let mut d = Drive::default();
                for (i, car) in d.traffic.iter_mut().enumerate().skip(1) {
                    car.s = 500. + i as f64 * 15.;
                }
                d.speed = 100. / 3.6;
                d.grip = road_grip(weather, 0.);
                let mut pulses = 0;
                let mut locked = false;
                for _ in 0..720 {
                    let prev = d.speed;
                    d.drive_in(&c, 1. / 120., weather);
                    assert_eq!(d.contacts.hit, 0.);
                    distances[index] += (prev + d.speed) / 240.;
                    if d.contacts.abs_pulse > 0. { pulses += 1; }
                    if d.brakes.rolling() == 0. {
                        locked = true;
                        assert!(d.brakes.steering_grip() < 0.1);
                    }
                    if off { assert!(!c.abs_active.get()); }
                    if d.speed == 0. { break; }
                }
                assert_eq!(d.speed, 0.);
                assert_eq!(locked, off && weather != Weather::Dry);
                assert_eq!(pulses == 0, off || weather == Weather::Dry);
                assert!(distances[index] > last[index]);
            }
            eprintln!("{} 100 km/h ABS on/off {:?}", weather.label(), distances);
            if weather == Weather::Dry {
                assert_eq!(distances[0], distances[1]);
                assert!(distances[0] < 18.);
            } else {
                assert!(distances[0] < distances[1]);
            }
            last = distances;
        }
    }

    #[test]
    fn switching_abs_during_snow_skid() {
        let c = Controls::default();
        c.manual.set(true);
        c.abs_off.set(true);
        c.pedals.set(8);
        let mut d = Drive::default();
        d.speed = 35.;
        d.grip = road_grip(Weather::Snow, 0.);
        for _ in 0..66 { d.drive_in(&c, 1. / 60., Weather::Snow); }
        assert_eq!(d.brakes.rolling(), 0.);
        c.abs_off.set(false);
        d.drive_in(&c, 1. / 60., Weather::Snow);
        assert!(d.contacts.abs_pulse > 0.);
        for _ in 0..60 { d.drive_in(&c, 1. / 60., Weather::Snow); }
        assert!(d.brakes.rolling() > 0.75 && !c.abs_active.get());
        c.abs_off.set(true);
        d.drive_in(&c, 1. / 60., Weather::Snow);
        assert!(!c.abs_active.get());
        assert_eq!(d.contacts.abs_pulse, 0.);
    }

    #[test]
    fn tunnel_steers_like_dry_from_portal_to_portal() {
        let c = Controls::default();
        c.manual.set(true);
        for held in [2, 1 | 8] {
            c.held.set(held);
            for s in [tunnel::ENTRY, tunnel::ENTRY + 6., tunnel::ENTRY + 120., tunnel::EXIT - 6.] {
                let run = |weather| {
                    let mut d = Drive::default();
                    d.progress = s as f64;
                    d.yaw = heading(s);
                    d.speed = 40.;
                    d.grip = road_grip(weather, 0.);
                    for _ in 0..16 {
                        d.drive_in(&c, 1. / 120., weather);
                        assert_eq!(d.grip, 1.);
                        assert_eq!(d.contacts.hit, 0.);
                    }
                    (d.yaw, d.x, d.speed)
                };
                let dry = run(Weather::Dry);
                assert_ne!(dry.0, heading(s));
                for weather in [Weather::Wet, Weather::Rain, Weather::Snow] {
                    assert_eq!(run(weather), dry);
                    assert_eq!(road_grip(weather, tunnel::EXIT), 1.);
                }
            }
        }
    }

    #[test]
    fn covered_pavement_brakes_like_dry_even_during_storms() {
        let c = Controls::default();
        c.manual.set(true);
        c.held.set(8);
        let mut reference = None;
        for weather in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow] {
            let mut d = Drive::default();
            d.progress = (tunnel::ENTRY + 70.) as f64;
            d.yaw = heading(d.progress as f32);
            d.speed = 38.;
            d.grip = road_grip(weather, 0.);
            for (i, car) in d.traffic.iter_mut().enumerate().skip(1) {
                car.s = d.progress + 300. + i as f64 * 12.;
            }
            for _ in 0..90 {
                d.drive_in(&c, 1. / 120., weather);
                assert_eq!(d.grip, 1.);
                assert_eq!(d.contacts.tire_surface, 0.);
                assert!(!c.abs_active.get());
                assert_eq!(d.contacts.abs_pulse, 0.);
            }
            assert_eq!(d.speed, *reference.get_or_insert(d.speed));
        }
    }

    #[test]
    fn held_brake_crossing_both_portals() {
        for weather in [Weather::Wet, Weather::Rain, Weather::Snow] {
            // Hold speed fixed to isolate road grip at 144 and 216 km/h.
            for speed in [40., 60.] {
                let mut b = brakes::Brakes::default();
                let mut pulses = [0; 3];
                let mut active_frames = 0;
                let mut s = tunnel::ENTRY - 60.;
                while s <= tunnel::EXIT + 60. {
                    let grip = tire_grip(weather, s, 0., heading(s), speed);
                    let (_, pulse) = b.step(1. / 120., speed, grip, 0., true);
                    let zone = if s < tunnel::ENTRY + 12. {
                        0
                    } else if s <= tunnel::EXIT - 12. {
                        assert_eq!(grip, 1.);
                        active_frames += b.active() as usize;
                        1
                    } else {
                        2
                    };
                    pulses[zone] += (pulse > 0.) as usize;
                    s += speed / 120.;
                }
                assert!(pulses[0] > 0 && pulses[2] > 0, "{speed} {pulses:?}");
                assert_eq!(pulses[1], 0);
                assert_eq!(active_frames, 0);
            }
        }
    }

    #[test]
    fn surface_handling() {
        let c = Controls::default();
        c.manual.set(true);
        let mut last = (0., 10.);
        let mut measured = [[0.; 2]; 4];
        for (i, weather) in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow].into_iter().enumerate() {
            let mut results = [0.; 2];
            for (index, held) in [8, 2].into_iter().enumerate() {
                let mut d = Drive::default();
                for (i, car) in d.traffic.iter_mut().enumerate().skip(1) {
                    car.s = 500. + i as f64 * 15.;
                }
                d.speed = if index == 0 { 100. / 3.6 } else { 40. };
                d.grip = road_grip(weather, 0.);
                let yaw = d.yaw;
                c.held.set(held);
                for _ in 0..if index == 0 { 480 } else { 30 } {
                    let prev = d.speed;
                    d.drive_in(&c, 1. / 120., weather);
                    assert_eq!(d.contacts.hit, 0.);
                    results[index] += (prev + d.speed) / 240.;
                    if d.speed == 0. { break; }
                }
                if index == 0 { assert_eq!(d.speed, 0.); }
                else { results[index] = (yaw - d.yaw).sin().abs(); }
            }
            eprintln!("{} stop/turn {:?}", weather.label(), results);
            assert!(results[0] > last.0 && results[1] < last.1 && results[1] > 0.);
            last = (results[0], results[1]);
            measured[i] = results;
        }
        for metric in 0..2 {
            let [dry, _, rain, snow] = measured.map(|result| result[metric]);
            assert!((rain - dry).abs() < (rain - snow).abs());
        }
        assert_eq!(road_grip(Weather::Dry, 100.), 1.);
        assert!(road_grip(Weather::Rain, tunnel::ENTRY + 140.) > road_grip(Weather::Rain, 0.));
        let mut deepest = 1.0_f32;
        for s in 0..900 {
            let s = s as f32;
            let grip = tire_grip(Weather::Rain, s, 0., heading(s), 50.);
            assert!(grip > (1. + road_grip(Weather::Snow, s)) * 0.5);
            deepest = deepest.min(grip);
        }
        assert!(deepest < road_grip(Weather::Rain, 0.) - 0.02);
    }

    #[test]
    fn slippery_traffic() {
        for weather in [Weather::Wet, Weather::Rain, Weather::Snow] {
            let mut d = Drive::default();
            let c = Controls::default();
            for _ in 0..7200 {
                d.drive_in(&c, 1. / 60., weather);
                for i in 1..GRID {
                    for j in 1..i {
                        let (a, b) = (d.traffic[i], d.traffic[j]);
                        assert!(gap(a.s, b.s).abs() >= 4.65 || (a.x - b.x).abs() >= 2.06);
                    }
                }
                if c.lap.get() > 1 { break; }
            }
            assert!(c.lap.get() > 1);
        }
    }

    #[test]
    fn cruise_changes_speed_in_clear_air() {
        let mut d = Drive::rolling_start();
        for (i, car) in d.traffic.iter_mut().enumerate().skip(1) {
            car.s = 500. + i as f64 * 15.;
        }
        let c = Controls::default();
        let mut lo = 69f32;
        let mut hi = 0f32;
        for _ in 0..600 {
            let before = d.speed;
            d.update(&c, 1. / 60.);
            assert!((d.speed - before).abs() <= 0.301);
            lo = lo.min(d.speed);
            hi = hi.max(d.speed);
        }
        eprintln!("clear road cruise {:.1} to {:.1} km/h", lo * 3.6, hi * 3.6);
        assert!(hi - lo > 3.);
    }
    #[test]
    fn drivers_adjust_line_and_pace_independently() {
        let mut d = Drive::default();
        let mut previous = Vec::new();
        for i in 0..GRID {
            let mut car = Rival::new(i);
            let mut others = [car; GRID];
            for o in &mut others { o.s = 250.; }
            let mut line = Vec::new();
            let mut speeds = Vec::new();
            d.elapsed = 0.;
            car.speed = d.race_target(0., i, 1.);
            for n in 0..900 {
                d.elapsed = n as f64 / 60.;
                let target = d.race_target(n as f32, i, 1.);
                car.plan(&others, i, target, 1. / 60., false, d.elapsed as f32, 1.);
                line.push(car.x - car.lane);
                speeds.push(car.speed);
            }
            let span = |xs: &[f32]| xs.iter().copied().fold(f32::MIN, f32::max)
                - xs.iter().copied().fold(f32::MAX, f32::min);
            let expected = if i == 0 { 0.24..0.53 } else { 0.54..1.09 };
            assert!(expected.contains(&span(&line)), "driver {i}, span {}", span(&line));
            assert!(span(&speeds) > 3.);
            assert_ne!(line, previous);
            previous = line;
        }
    }
    #[test]
    fn shuffled_grid_covers_all_teams_slots_and_driver_profiles() {
        let c=Controls::default();
        let mut places=[false;GRID];
        let mut teams=[false;PAINTS.len()];
        let mut pole=[false;PAINTS.len()];
        let mut leaders=[false;PAINTS.len()];
        let mut swaps=0;
        for seed in 1..=96 {
            let mut d=Drive::draw_grid(&c,seed);
            places[c.place.get() as usize-1]=true;
            teams[d.teams[0]]=true;
            for team in 0..PAINTS.len() {
                assert_eq!(d.teams.iter().filter(|&&v|v==team).count(),2);
            }
            let leader=|d:&Drive| (0..GRID).max_by(|&a,&b|d.traffic[a].s.total_cmp(&d.traffic[b].s)).unwrap();
            let initial=leader(&d);
            pole[d.teams[initial]]=true;
            for _ in 0..600 { d.update(&c,1./60.); }
            let front=leader(&d);
            leaders[d.teams[front]]=true;
            swaps+=usize::from(initial!=front);
        }
        eprintln!("Leader changed by 8 seconds from green in {swaps}/96 starts");
        assert!(places.into_iter().all(|v|v));
        assert!(teams.into_iter().chain(pole).chain(leaders).all(|v|v));
        assert!(swaps>=24);
    }
    #[test]
    fn grid_holds_every_car_then_accelerates() {
        let c = Controls::default();
        let mut d = Drive::draw_grid(&c, 42);
        let grid = d.traffic;
        for beat in [3., 2., 1.] {
            assert!((d.start_signal().unwrap() - beat).abs() < 0.001);
            for _ in 0..60 { d.update(&c, 1. / 60.); }
        }
        assert_eq!(d.progress, grid[0].s);
        assert_eq!(d.elapsed, 0.);
        assert_eq!(c.place.get(), 1+grid.iter().filter(|r|r.s>d.progress).count() as u32);
        for (r, original) in d.traffic.iter().zip(grid) {
            assert_eq!((r.speed, r.s, r.x), (0., original.s, original.x));
        }
        for _ in 0..30 { d.update(&c, 1. / 60.); }
        assert!(d.speed > 4. && d.speed <= 6.1);
        assert!(d.start_signal().unwrap() < 0.);
        assert!(d.traffic.iter().any(|r| r.speed == 0.));
        assert!(d.traffic.iter().any(|r| r.speed > 4.));
        for _ in 0..180 { d.update(&c,1./60.); }
        assert_eq!(d.start_signal(), None);
        let (lo,hi)=d.traffic.iter().fold((69f32,0f32),|(lo,hi),r|(lo.min(r.speed),hi.max(r.speed)));
        assert!(hi-lo>15., "launch speeds {lo}..{hi}");
    }

    #[test]
    fn first_crossing_starts_timer() {
        let c = Controls::default();
        c.manual.set(true);
        let mut d = Drive::draw_grid(&c, 42);
        c.held.set(4);
        for _ in 0..205 {
            d.update(&c, 1. / 60.);
        }
        assert!(d.progress > 0. && d.progress < START_LINE as f64);
        assert_eq!(c.tenths.get(), 0);
        for _ in 0..300 {
            d.update(&c, 1. / 60.);
            if c.tenths.get() > 0 {
                break;
            }
        }
        assert!(d.progress > START_LINE as f64);
        assert_eq!(c.lap.get(), 1);
        assert!(c.tenths.get() > 0 && c.tenths.get() < 10);
        assert_eq!(c.best.get(), 0);
    }
    #[test]
    fn lap_wrap_waits_for_grandstand() {
        let c = Controls::default();
        let mut d = Drive::rolling_start();
        for i in 0..GRID {
            let (s, x) = grid_slot(i);
            assert!((d.traffic[i].s - (s + GRID_ORIGIN) as f64).abs() < 0.0001);
            assert_eq!(d.traffic[i].x, x);
        }
        let front = d
            .traffic
            .iter()
            .map(|r| r.s as f32 + GRID_FRONT)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((START_LINE - 3. - front).abs() < 0.001);
        d.progress = LAP as f64 - 0.01;
        d.elapsed = 40.;
        d.update(&c, 1. / 60.);
        assert_eq!(c.lap.get(), 1);
        assert!(c.tenths.get() >= 400);
        d.progress = (LAP + START_LINE) as f64 - 0.01;
        d.update(&c, 1. / 60.);
        assert_eq!(c.lap.get(), 2);
        assert_eq!(c.tenths.get(), 0);
    }
    #[test]
    fn release_time_depends_on_steering_deflection() {
        for direction in [-1., 1.] {
            let mut d = Drive::default();
            d.steering_rate(direction, 0.04);
            assert!(d.front_angle() * direction < 0.);
            d.steering_rate(0., 0.021);
            assert_eq!(d.front_angle(), 0.);
            d.steering_rate(direction, 0.20);
            d.steering_rate(0., 0.05);
            assert!((d.steer - direction * 0.5).abs() < 0.0001);
            d.steering_rate(0., 0.051);
            assert_eq!(d.front_angle(), 0.);
        }
    }

    #[test]
    fn steering_builds_caps_and_releases() {
        for speed in [0., 8., 39., 69.] {
            for dir in [-1., 1.] {
                let mut d = Drive {
                    speed,
                    ..Drive::default()
                };
                let tick =
                    |d: &mut Drive, input: f32| d.steering_rate(dir * input, 1. / 120.) * dir;
                let cap = (speed * 0.05125).min(0.6375 + 0.00375 * speed);
                for i in 1..=120 {
                    let rate = tick(&mut d, 1.);
                    assert!(rate >= 0. && rate <= cap + 1e-6);
                    if i == 12 {
                        assert!((rate - 0.50 * cap).abs() < 1e-5);
                    }
                    if i == 24 {
                        assert!((rate - cap).abs() < 1e-5);
                    }
                    if i == 45 {
                        assert!((rate - 0.89 * cap).abs() < 1e-5);
                    }
                    if i >= 66 {
                        assert!((rate - 0.78 * cap).abs() < 1e-5);
                    }
                }
                for _ in 0..13 {
                    tick(&mut d, 0.);
                }
                assert_eq!(d.steer, 0.);
                for _ in 0..12 {
                    tick(&mut d, 1.);
                }
                for _ in 0..4 {
                    tick(&mut d, -1.);
                }
                assert!(dir * d.steer < 0. && d.steer.abs() < 0.04);
            }
        }
    }
    #[test]
    fn chase_follows_input_then_centers() {
        for fps in [30, 60, 120] {
            for dir in [-1., 1.] {
                let c = Controls::default();
                let key = if dir > 0. { "ArrowRight" } else { "ArrowLeft" };
                let mut d = Drive::default();
                let dt = 1. / fps as f32;
                c.key(key, true, &Cell::new(false), false);
                for _ in 0..fps / 10 {
                    d.update(&c, dt);
                }
                assert!((0.0..0.06).contains(&(dir * d.camera_shift)));
                for _ in 0..(fps * 4 / 10) {
                    d.update(&c, dt);
                }
                assert!((0.34..0.54).contains(&(dir * d.camera_shift)));
                c.key(key, false, &Cell::new(false), false);
                for _ in 0..fps / 2 {
                    d.update(&c, dt);
                }
                assert!(d.camera_shift.abs() < 0.013);
            }
        }
    }
    #[test]
    fn tire_demand_tracks_speed_and_steering() {
        let mut d = Drive::default();
        let c = Controls::default();
        let pause = Cell::new(false);
        d.speed = 40.;
        c.key("KeyD", true, &pause, false);
        d.update(&c, 0.04);
        assert_eq!(d.contacts.skid, 0.);
        for _ in 0..4 { d.update(&c, 1. / 60.); }
        assert_eq!(d.contacts.skid, 0.);
        for _ in 0..8 { d.update(&c, 1. / 60.); }
        assert_eq!(d.contacts.skid, 0.);
        c.key("KeyD", false, &pause, false);
        for _ in 0..8 { d.update(&c, 1. / 60.); }
        assert_eq!(d.contacts.skid, 0.);
        // Start straight with room for normal then sustained braking.
        let mut d = Drive::default();
        d.speed = 41.;
        for (i, car) in d.traffic.iter_mut().enumerate().skip(1) {
            car.s = 500. + i as f64 * 15.;
        }
        c.key("KeyS", true, &pause, false);
        d.update(&c, 0.12);
        assert_eq!(d.contacts.skid, 0.);
        d.update(&c, 0.12);
        assert_eq!(d.contacts.skid, 0.);
        d.update(&c, 0.56);
        let expected = 0.84 * ((d.speed - 22.) / 9.).clamp(0., 1.);
        assert!(expected > 0. && (d.contacts.skid - expected).abs() < 0.001);
        c.key("KeyS", false, &pause, false);
        d.update(&c, 0.05);
        d.speed = 55.;
        c.key("KeyS", true, &pause, false);
        d.update(&c, 0.26);
        assert!((0.80..=0.84).contains(&d.contacts.skid));
        d.speed = 7.;
        d.update(&c, 0.02);
        assert_eq!(d.contacts.skid, 0.);
    }
    #[test]
    fn quick_reversal_breaks_grip_at_moderate_speed() {
        let mut d = Drive::default();
        d.speed = 30.;
        let c = Controls::default();
        let pause = Cell::new(false);
        for (index, key) in ["KeyA", "KeyD", "KeyA"].into_iter().enumerate() {
            c.key(key, true, &pause, false);
            for _ in 0..16 { d.update(&c, 1. / 60.); }
            if index < 2 {
                assert_eq!(d.contacts.skid, 0.);
            } else {
                assert!(d.contacts.skid > 0.6);
            }
            c.key(key, false, &pause, false);
        }
    }
    #[test]
    fn gentle_tap_and_wall_slide() {
        let mut d = Drive::default();
        let c = Controls::default();
        c.key("KeyD", true, &Cell::new(false), false);
        c.key("KeyW", true, &Cell::new(false), false);
        let yaw = d.yaw;
        for _ in 0..6 {
            d.update(&c, 1. / 60.);
        }
        assert!((d.yaw - yaw).abs() < 0.02);
        let mut touched = false;
        let mut wall_hits = 0;
        for _ in 0..100 {
            let (last, angle) = (d.progress, d.yaw);
            d.update(&c, 1. / 60.);
            touched |= d.x > 5.17;
            if d.contacts.wall && d.contacts.hit > 0. {
                wall_hits += 1;
            }
            assert!(d.progress - last > 0.4);
            assert!((angle - d.yaw).abs() < 0.025);
        }
        assert!(touched);
        assert_eq!(wall_hits, 1);
        assert!(d.contacts.scrape > 0.);
        assert!(d.sparks.active());
    }
    #[test]
    fn bumper_transfers_speed_both_ways() {
        for sign in [-1., 1.] {
            for base in [0., LAP - 0.01] {
                let mut d = Drive::default();
                let c = Controls::default();
                c.manual.set(true);
                d.progress = base as f64;
                d.yaw = heading(base);
                d.speed = 30. + sign * 10.;
                let rival = &mut d.traffic[1];
                rival.x = 0.;
                rival.lane = 0.;
                rival.speed = 30. - sign * 10.;
                rival.s = (base + sign * 4.89).rem_euclid(LAP) as f64;
                let old = rival.s;
                d.update(&c, 1. / 120.);
                assert!(d.progress >= base as f64 && d.traffic[1].s >= old);
                assert!(sign * (d.traffic[1].speed - d.speed) > 1.);
                assert!((d.speed + d.traffic[1].speed - 60.).abs() < 0.25);
                assert!(gap(d.progress, d.traffic[1].s).abs() >= 4.849);
                assert!(d.contacts.hit > 15. && !d.contacts.wall);
                assert!(d.sparks.active());
            }
        }
    }
    #[test]
    fn side_contact_preserves_forward_travel() {
        let mut d = Drive::default();
        let c = Controls::default();
        c.manual.set(true);
        d.traffic[1].x = 2.19;
        d.traffic[1].s = 1.5;
        d.traffic[1].speed = 36.;
        d.yaw -= 0.12;
        for _ in 0..8 {
            let prev = d.progress;
            d.update(&c, 1. / 60.);
            assert!(d.progress - prev > 0.56);
            assert!((d.traffic[1].x - d.x).abs() > 2.16);
        }
        assert!(d.sparks.active());
        d.sparks.step(0.4);
        assert!(!d.sparks.active());
    }
    #[test]
    fn no_steering_holds_world_heading() {
        let mut d = Drive::default();
        let c = Controls::default();
        c.manual.set(true);
        d.progress = 310.;
        d.yaw = heading(310.);
        let initial = d.yaw;
        for _ in 0..35 {
            d.update(&c, 1. / 60.);
        }
        assert_eq!(initial, d.yaw);
        assert!(d.x.abs() > 0.1, "{}", d.x);
        c.key("ArrowRight", true, &Cell::new(false), false);
        d.update(&c, 1. / 60.);
        assert!(d.yaw < initial);
    }
    #[test]
    fn merging_traffic_cannot_shove_autopilot() {
        let mut d = Drive::default();
        let c = Controls::default();
        c.key("KeyT", true, &Cell::new(false), false);
        for _ in 0..1250 {
            let before = d.x;
            d.update(&c, 1. / 60.);
            assert!((d.x - before).abs() <= 5.31 / 60.);
        }
    }
    #[test]
    fn pass_stopped_car_in_every_lane() {
        for lane in [-5., -3.5, -2., -1.7, -1., 0., 1., 1.7, 2., 3.5, 5.] {
            let mut d = Drive::default();
            let c = Controls::default();
            c.manual.set(true);
            d.x = lane;
            d.progress = 240.;
            d.speed = 0.;
            d.yaw = heading(240.);
            let mut passed = 0;
            for k in 0..1500 {
                let prev = d.traffic;
                d.update(&c, 1. / 60.);
                for (i, r) in d.traffic.iter().enumerate().skip(1) {
                    assert!((r.x - prev[i].x).abs() < 0.0001 + 0.46 * (r.s - prev[i].s) as f32);
                    assert!(
                        (r.s - 240.).abs() > 4.68 || (r.x - lane).abs() > 2.07,
                        "lane {lane} step {k} car {i}"
                    );
                }
                passed = d.traffic[1..].iter().filter(|r| r.s > 250.).count();
            }
            assert_eq!(passed, GRID - 1, "lane {lane}");
        }
    }
    #[test]
    fn confidence_changes_straight_speed_and_corner_pace() {
        let c = Controls::default();
        let mut d = Drive::draw_grid(&c, 42);
        c.manual.set(true);
        let mut peak = [0f32; GRID];
        // Sample near maximum curvature even when track geometry changes.
        let tightest = (0..LAP as usize).map(|i| curvature(i as f32)).fold(0., f32::max);
        assert!(tightest > 0.010);
        let mut at_apex = [0f32; GRID];
        for _ in 0..3600 {
            d.update(&c, 1. / 60.);
            for (i,r) in d.traffic.iter().enumerate().skip(1) {
                peak[i] = peak[i].max(r.speed);
                if curvature(r.s as f32) > tightest * 0.99 { at_apex[i] = at_apex[i].max(r.speed); }
            }
        }
        eprintln!("rival peaks {peak:?} apex {at_apex:?}");
        assert!(peak[1..].iter().all(|&speed| speed >= 43. && speed <= TOP_SPEED));
        assert!(peak[1..].iter().any(|&speed| speed > 66.));
        assert!(peak[1..].iter().any(|&speed| speed < 48.));
        assert!(at_apex[1..].iter().all(|&speed| speed > 0. && speed < 63.));
    }
    #[test]
    fn finish_tracking_keeps_moving_to_last_frame() {
        let cut = FINISH_HOLD;
        let end = cut + RESULT_SECONDS;
        assert_eq!(finish_travel(cut, 40.), 14.);
        for speed in [2., 28., 68.] {
            let last = finish_travel(end, speed) - finish_travel(end - 1., speed);
            assert!((last - speed).abs() < 0.001);
            assert!((last - (finish_travel(cut + 1., speed) - finish_travel(cut, speed))).abs() < 0.001);
        }
    }

    #[test]
    fn race_finishes_after_three_full_laps_and_restart_clears_result() {
        for rank in [1u32, 2, GRID as u32] {
            let c = Controls::default();
            let mut d = Drive::default();
            c.race(&Cell::new(false));
            d.update(&c, 1./60.);
            assert!(c.racing.get());
            d.grid_wait = 0.;
            for lap in 0..=3 {
                let line = START_LINE as f64 + lap as f64 * LAP as f64;
                d.progress = line - 0.05;
                d.speed = 35.;
                d.yaw = heading(START_LINE);
                d.elapsed = 4. + 45. * lap as f64;
                for (i,r) in d.traffic.iter_mut().enumerate().skip(1) {
                    r.s = line + if i < rank as usize { 10. * i as f64 } else { -10. * i as f64 };
                }
                d.update(&c,1./60.);
                assert_eq!(c.finish_ms.get() > 0, lap == 3);
                assert_eq!(c.lap.get(), (lap + 1).min(3));
            }
            assert_eq!(c.place.get(),rank);
            assert_eq!(c.finish_ms.get(),139001);
            let stop = d.progress;
            d.update(&c,1./60.);
            assert_eq!(d.progress,stop);
            let first_draw=d.draw;
            // Sample just after camera cut, then advance through result.
            for _ in 0..(FINISH_HOLD * 60.).ceil() as usize { d.update(&c, 1./60.); }
            assert_eq!(first_draw, d.draw);
            assert!(c.result_age.get() >= FINISH_HOLD);
            assert_eq!(c.place.get(), rank);
            for _ in 0..(RESULT_SECONDS * 60.).ceil() as usize { d.update(&c, 1./60.); }
            assert_ne!(first_draw,d.draw);
            assert!(!c.manual.get() && !c.racing.get());
            assert!(d.grid_wait>1.9);
            assert!(d.traffic.iter().all(|r| r.speed==0.));
            assert_eq!(c.finish_ms.get(),0);
            assert_eq!(d.progress,d.traffic[0].s);
        }
    }
    #[test]
    fn full_grid_changes_positions_over_three_laps() {
        let c = Controls::default();
        let mut d = Drive::draw_grid(&c, 42);
        let first_draw = d.draw;
        let mut positions = Vec::new();
        let mut passes = 0;
        for _ in 0..12000 {
            let previous = d.traffic;
            d.update(&c, 1. / 60.);
            if d.draw != first_draw {
                assert_eq!(c.finish_ms.get(),0);
                assert_eq!(d.speed,0.);
                assert_eq!(c.lap.get(),1);
                break;
            }
            for i in 1..GRID {
                for j in 1..i {
                    if (previous[i].s - previous[j].s) * (d.traffic[i].s - d.traffic[j].s) < 0. {
                        passes += 1;
                    }
                }
            }
            if c.lap.get() > positions.len() as u32 + 1 {
                positions.push(c.place.get());

            }
        }
        eprintln!("3 laps, autopilot positions {positions:?}, rival position swaps {passes}");
        assert_ne!(first_draw,d.draw);
        assert_eq!(positions.len(), 2);
        assert!(positions.iter().any(|&p| p < GRID as u32 - 2));
        assert!(passes > 10);
    }
    #[test]
    fn traffic_and_lap() {
        let mut d = Drive::default();
        let c = Controls::default();
        let mut change = false;
        let mut passes = 0;
        for _ in 0..5400 {
            let before = d.traffic;
            d.update(&c, 1. / 60.);
            for i in 1..GRID {
                for j in 1..i {
                    let (a, b) = (d.traffic[i], d.traffic[j]);
                    if (a.s - b.s) * (before[i].s - before[j].s) < 0. {
                        passes += 1;
                    }
                    assert!(gap(a.s, b.s).abs() >= 4.65 || (a.x - b.x).abs() >= 2.06);
                }
            }
            for r in &d.traffic[1..] {
                assert!(r.x.abs() <= 4.9 && r.speed >= 0.);
                change |= r.x.abs() < 1.;
            }
        }
        assert!(c.lap.get() > 1);
        assert!(change);
        assert!(passes > 0);
    }
}
