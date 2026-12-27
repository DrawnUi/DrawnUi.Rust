// Reduced single-wheel model for Coast's shared axle speed. Pressure and
// grip limit use equivalent vehicle deceleration (m/s² in game units).
#[derive(Default)]
pub(super) struct Brakes {
    held: f32,
    firm: bool,
    approach: f32,
    pressure: f32,
    slip: f32,
    relief: f32,
    active: bool,
    releases: u8,
    recovered_grip: f32,
    burst_age: f32,
}

impl Brakes {
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn hard(&self) -> bool {
        self.active || self.firm
    }

    pub fn rolling(&self) -> f32 {
        1. - self.slip
    }

    // Same tire curve in both modes. Past peak slip, sliding costs more
    // longitudinal grip on slick surfaces and leaves little lateral grip.
    fn slide(&self) -> f32 {
        let t = ((self.slip - 0.12) / 0.48).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    pub fn steering_grip(&self) -> f32 {
        1. - 0.96 * self.slide()
    }

    pub fn step(&mut self, dt: f32, speed: f32, grip: f32, corner: f32, abs: bool) -> (f32, f32) {
        // Coast rule: no pump on dry pavement, including sheltered roads.
        let abs = abs && grip < 1.;
        if grip >= 1. {
            self.active = false;
            self.relief = 0.;
            self.recovered_grip = 0.;
            self.slip = self.slip.min(0.12);
        }
        // Digital pedal starts at service pressure. A sustained hold or
        // high-speed approach can request more, but only slip fires ABS.
        if self.held == 0. {
            self.approach = speed;
        }
        self.held += dt;
        let sustained = ((self.held - 0.40) / 0.36).clamp(0., 1.);
        let fast = ((self.approach - 41.) / 10.).clamp(0., 1.);
        let firm = sustained.max(fast);
        // Progressive sport brakes. Scale tire limit and pedal force together
        // so low-speed bite preserves surface grip and ABS slip thresholds.
        let bite = 1. + 0.52 * (1. - speed / 36.).max(0.).powi(2);
        // Gentle corrections on dry pavement should not start the pump.
        // Preserve the original cornering penalty on slippery surfaces.
        let hard_turn = ((corner - 0.5) * 2.).max(0.);
        let turn = hard_turn + (corner - hard_turn) * ((1. - grip) / 0.12).min(1.);
        let limit = 23. * grip * (1. - turn * (0.12 + 0.23 * (1. - grip))) * bite;
        // Normal braking should use most available traction immediately.
        let service = 0.96 * limit;
        // A fast approach builds pressure sooner. It does not increase maximum
        // pressure beyond straight dry grip. Reserve dry slip for hard cornering.
        let full = (self.approach * 1.45 * bite).clamp(service, 22.8 * bite);
        self.firm = firm > 0.42 && self.approach > 22.;
        let mut demand = service + (full - service) * firm;
        if grip >= 1. { demand = demand.min(limit); }
        let sliding = limit * (1. - (0.22 + 0.28 * (1. - grip)) * self.slide());
        if speed < 3.5 {
            // Cut out pump near rest without spinning locked wheels back up.
            if speed > 0. && self.slip >= 0.6 && demand >= sliding {
                self.active = false;
                self.relief = 0.;
                return (sliding, 0.);
            }
            *self = Self::default();
            return (demand.min(limit), 0.);
        }

        // Wheel inertia integrates excess torque into a difference between
        // wheel and road speeds. Below peak slip use exact linear relaxation
        // so small wheel speeds remain stable at variable display rates.
        const PEAK: f32 = 0.12;
        let mut pulse = 0.;
        let traction = limit / bite;
        // After finding peak pressure, hold just below it. Re-arm on a
        // meaningful loss of grip, not repeatedly against the same limit.
        if !abs || traction < 0.92 * self.recovered_grip {
            self.recovered_grip = 0.;
        }
        if self.recovered_grip > 0. {
            self.recovered_grip = self.recovered_grip.max(traction);
        }
        if self.active {
            self.burst_age += dt;
            if self.relief <= 0.
                && self.slip < 0.14
                && (self.releases >= 3 || self.burst_age >= 0.32)
            {
                self.recovered_grip = traction;
            }
        }
        // Finish on steady pedal pressure well before the last wheel turns.
        let low = speed <= 10.;
        if abs && ((low && demand > sliding) || self.recovered_grip > 0.) {
            demand = demand.min(0.98 * limit);
            if self.slip > 0.14 {
                demand = demand.min(0.8 * sliding);
            }
        }
        if !abs || low || demand <= sliding || self.recovered_grip > 0. {
            self.active = false;
            self.relief = 0.;
            self.releases = 0;
            self.burst_age = 0.;
        } else if self.relief <= 0. && self.slip >= 0.135 {
            self.active = true;
            self.relief = 0.028;
            self.releases = self.releases.saturating_add(1);
            pulse = (0.55 + (demand / sliding - 1.) * 0.7).min(1.);
        }
        if self.relief > 0. {
            self.pressure = 0.74 * sliding;
            self.relief = (self.relief - dt).max(0.);
        } else {
            let ramp = if self.active {
                5.4 * limit
            } else {
                430. * bite * bite + 3200. * (1. - speed / 12.).max(0.)
            };
            self.pressure = (self.pressure + ramp * dt).min(demand);
        }

        let inertia = 8. / speed;
        let start = self.slip;
        let equilibrium = PEAK * self.pressure / limit;
        let rate = inertia * limit / PEAK;
        if start >= PEAK {
            // Once locked, excess brake torque cannot spin wheel backwards.
            // Tire force still comes from sliding friction at full slip.
            self.slip = (start + dt * inertia * (self.pressure - sliding)).clamp(0., 1.);
            return (sliding, pulse);
        }
        self.slip += (equilibrium - start) * (1. - (-rate * dt).exp());
        self.slip = self.slip.clamp(0., 1.);
        // Integrate tire force over this step instead of sampling its endpoint.
        let decel = self.pressure - (self.slip - start) / (dt * inertia).max(1e-6);
        (decel.clamp(0., limit), pulse)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modulates_near_lock_and_retains_rotation() {
        for grip in [0.88, 0.76, 0.55] {
            let mut b = Brakes::default();
            let mut pulses = 0;
            let mut min = 1.;
            let mut max = 0.;
            for i in 0..216 {
                let (force, pulse) = b.step(1. / 120., 40., grip, 0., true);
                if pulse > 0. {
                    pulses += 1;
                }
                assert!(b.rolling() > 0.76 && b.rolling() <= 1.);
                if i > 65 {
                    min = f32::min(min, force / (23. * grip));
                    max = f32::max(max, force / (23. * grip));
                }
            }
            eprintln!("grip {grip} pressure releases {pulses}, force {min:.3}..{max:.3}");
            assert!((2..=3).contains(&pulses));
            assert!(min < 0.96 && max > 0.99);
            assert!(!b.active());
            assert_eq!(b.step(1. / 120., 3., grip, 0., true).1, 0.);
            assert!(!b.active());
        }
    }

    #[test]
    fn short_service_braking_and_fast_approach() {
        for grip in [1., 0.88, 0.76, 0.55] {
            let mut ordinary = Brakes::default();
            let mut fast = Brakes::default();
            let mut pulses = 0;
            for _ in 0..48 {
                assert_eq!(ordinary.step(1. / 120., 35., grip, 0., true).1, 0.);
                assert!(!ordinary.hard());
                if fast.step(1. / 120., 55., grip, 0., true).1 > 0. {
                    pulses += 1;
                }
            }
            assert_eq!(pulses > 0, grip < 1.);
            let held = (0..120).any(|_| ordinary.step(1. / 120., 35., grip, 0., true).1 > 0.);
            assert_eq!(held, grip < 1.);
        }
    }

    #[test]
    fn lower_speed_increases_braking_force_on_every_surface() {
        for grip in [1., 0.88, 0.76, 0.55] {
            let mut last = 0.;
            for kmh in [100., 60., 40., 20., 10.] {
                let mut b = Brakes::default();
                let mut speed = kmh / 3.6;
                let mut elapsed = 0.;
                while speed > 0. {
                    let force = b.step(1. / 120., speed, grip, 0., true).0;
                    // Count only moving fraction of final tick for short stops.
                    elapsed += (speed / force).min(1. / 120.);
                    speed -= force / 120.;
                    assert!(elapsed < 4.);
                }
                let mean = (kmh / 3.6) / elapsed;
                assert!(mean > last, "{grip} {kmh}: {mean} <= {last}");
                last = mean;
            }
        }
    }

    #[test]
    fn short_abs_bursts_end_while_vehicle_is_moving() {
        for (kmh, grip) in [(200., 0.88), (100., 0.88), (100., 0.76), (100., 0.55)] {
            let mut b = Brakes::default();
            let mut speed = kmh / 3.6;
            let mut pulses = 0;
            let mut active = 0;
            let mut quiet = 0;
            for _ in 0..720 {
                let (force, pulse) = b.step(1. / 120., speed, grip, 0., true);
                if pulse > 0. {
                    assert!(b.active());
                    pulses += 1;
                }
                if b.active() {
                    assert!(speed > 10.);
                    active += 1;
                    quiet = 0;
                } else {
                    quiet += 1;
                }
                speed -= force / 120.;
                if speed <= 0. {
                    break;
                }
            }
            assert!(speed <= 0. && (1..=3).contains(&pulses));
            assert!(active <= 44 && quiet >= 30);
        }
    }

    #[test]
    fn dry_never_pumps_even_under_combined_demand() {
        for speed in [15., 35., 41., 60., 72.] {
            let mut b = Brakes::default();
            for _ in 0..240 {
                assert_eq!(b.step(1. / 120., speed, 1., 0., true).1, 0.);
                assert!(!b.active());
            }
            for _ in 0..240 {
                assert_eq!(b.step(1. / 120., speed, 1., 1., true).1, 0.);
                assert!(!b.active());
            }
        }
    }

    #[test]
    fn grip_loss_changes_intervention_at_same_speed() {
        let mut b = Brakes::default();
        for _ in 0..100 {
            assert_eq!(b.step(1. / 120., 14., 1., 0., true).1, 0.);
        }
        assert!(!b.active());
        assert!((0..12).any(|_| b.step(1. / 120., 14., 0.62, 0., true).1 > 0.));
        b.step(1. / 120., 14., 1., 0., true);
        assert!(!b.active());
    }
}
